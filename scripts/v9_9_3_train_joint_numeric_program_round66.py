#!/usr/bin/env python3
"""Joint numeric program template and argument binding with bounded search.

Train templates and complete source-span pointers from human FinQA train.
At inference all candidates derive from raw text; no gold retrieval is used.
Execute beams in Rust and accept the highest scoring arithmetically valid
program. This is a research hypothesis, not a semantic decision authority.
"""
import argparse,collections,decimal,json,random,subprocess,math
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_numeric_compiler_round65 import (
    ROOT,DIR,MANIFEST,ROLE_FREEZE,ArcParser,SpanGraph,checked,sha,read,context,token_list,raw_eligible,grams,MAX_GRAMS
)
SEED=104
SPAN_REPORT="c91ed8b05e2cb36ae27654c118acca6c1487a3529700cd02b02b87a792483e51"
PRIOR="92825ea920b482df81ad9c878c46fbbd99e777c5b28fdcb0ad2fa771f5508f0c"
OUT=ROOT/"target/round66/joint-program"
EXE=ROOT/"target/round65/numeric-program-v2-debug.exe"
WIDTH=4
TEMPLATES=3

def template(program):
    shape=[];targets=[]
    for st in program:
        args=[]
        for a in st["args"]:
            if a["kind"]=="number":
                args.append(("pointer",len(targets)));targets.append(a["pointers"])
            elif a["kind"]=="constant":args.append(("constant",a["value"]))
            else:args.append(("step",a["index"]))
        shape.append((st["op"],tuple(args)))
    return tuple(shape),targets

@torch.no_grad()
def capture(rows,encoder,vocab):
    keys=set();items=[]
    for r in rows:
        if not raw_eligible(r):items.append(None);continue
        q=tuple(token_list(r["question"]));cs=[context(r,n) for n in r["numbers"]]
        keys.add(q);keys.update(t for t,_ in cs);items.append((q,cs))
    cache={};keys=sorted(keys)
    for i in range(0,len(keys),128):
        seq=keys[i:i+128];m=max(len(x) for x in seq)+1
        w=torch.zeros(len(seq),m,dtype=torch.long);c=torch.zeros(len(seq),m,MAX_GRAMS,dtype=torch.long);mask=torch.zeros(len(seq),m,dtype=torch.bool)
        for j,t in enumerate(seq):
            n=len(t)+1;w[j,:n]=torch.tensor([2]+[vocab.get(x.casefold(),1) for x in t])
            c[j,:n]=torch.tensor([[0]*MAX_GRAMS]+[grams(x) for x in t]);mask[j,:n]=True
        h=encoder.encode(w,c,mask)
        for j,t in enumerate(seq):cache[t]=h[j,:len(t)].clone()
        if (i//128)%50==0:print("capture",i,len(keys),flush=True)
    output=[]
    for r,item in zip(rows,items,strict=True):
        if item is None:output.append(None);continue
        q,cs=item;count=len(cs);length=max(len(t) for t,_ in cs)
        ctx=torch.zeros(count,length,128);mask=torch.zeros(count,length,dtype=torch.bool)
        exact=torch.zeros(count,len(q),length);center=[];numeric=[]
        for j,((t,k),n) in enumerate(zip(cs,r["numbers"],strict=True)):
            h=cache[t];ctx[j,:len(t)]=h;mask[j,:len(t)]=True;center.append(h[k])
            exact[j,:,:len(t)]=torch.tensor([[float(a.casefold()==b.casefold() and a.isalnum()) for b in t] for a in q])
            v=float(decimal.Decimal(n["value"]))
            numeric.append([float(v<0),math.log1p(abs(v))/20.,float(n["surface"].endswith("%")),float(r["records"][n["record"]]["id"]=="question"),n["record"]/128.,n["start"]/16384.])
        output.append(dict(row=r,q=cache[q],ctx=ctx,mask=mask,exact=exact,center=torch.stack(center),numeric=torch.tensor(numeric)))
    return output

class JointCompiler(nn.Module):
    def __init__(self,n_templates):
        super().__init__()
        self.q=nn.Linear(128,64);self.k=nn.Linear(128,64);self.v=nn.Linear(128,64)
        self.template=nn.Sequential(nn.Linear(128*2,128),nn.GELU(),nn.Dropout(.1),nn.Linear(128,n_templates))
        self.template_embed=nn.Embedding(n_templates,64);self.position=nn.Embedding(12,64)
        self.local=nn.Sequential(nn.Linear(64*4+2,96),nn.GELU(),nn.Linear(96,64))
        self.center=nn.Linear(128+6,64)
        self.slot=nn.Linear(64*2,64)
        self.rank=nn.Sequential(nn.Linear(64*4,96),nn.GELU(),nn.Linear(96,1))
        self.state=nn.GRUCell(64,64)
    def encode(self,e):
        q=self.q(e["q"]);k=self.k(e["ctx"]);v=self.v(e["ctx"])
        sim=torch.einsum("qd,ntd->nqt",F.normalize(q,dim=-1),F.normalize(k,dim=-1))
        w=(4*sim+2*e["exact"]).masked_fill(~e["mask"][:,None],-1e4).softmax(-1)
        align=w@v;query=q[None].expand_as(align)
        features=torch.stack(((w*sim).sum(-1),(w*e["exact"]).sum(-1)),-1)
        local=self.local(torch.cat((query,align,query-align,query*align,features),-1))
        c=self.center(torch.cat((e["center"],e["numeric"]),-1))
        tpl=self.template(torch.cat((e["q"].mean(0),e["q"].amax(0)),-1))
        return q,local,c,tpl
    def pointer(self,enc,template_id,pos,state):
        q,local,c,_=enc
        slot=self.slot(torch.cat((self.template_embed.weight[template_id]+self.position.weight[pos],state),-1))
        attention=(q@slot/8).softmax(0)
        aligned=torch.einsum("q,nqd->nd",attention,local)
        features=torch.cat((aligned,c,slot[None].expand(len(c),-1),state[None].expand(len(c),-1)),-1)
        return self.rank(features).squeeze(-1),aligned+c
    def loss(self,e,shape,targets,index):
        enc=self.encode(e);tid=index[shape]
        loss=[F.cross_entropy(enc[3][None],torch.tensor([tid]))]
        state=self.template_embed.weight[tid]
        for i,gold in enumerate(targets):
            z,reps=self.pointer(enc,tid,i,state)
            loss.append(-torch.logsumexp(z.log_softmax(0)[gold],0))
            state=self.state(reps[gold].mean(0),state)
        return torch.stack(loss).mean()
    @torch.no_grad()
    def proposals(self,e,shapes):
        enc=self.encode(e);scores=enc[3].log_softmax(0);out=[]
        for tid in scores.topk(min(TEMPLATES,len(shapes))).indices.tolist():
            shape=shapes[tid]
            n=sum(k=="pointer" for _,args in shape for k,_ in args)
            beams=[(float(scores[tid]),[],self.template_embed.weight[tid])]
            for i in range(n):
                next_beams=[]
                for score,selected,state in beams:
                    z,reps=self.pointer(enc,tid,i,state);p=z.log_softmax(0)
                    for ix in p.topk(min(WIDTH,len(p))).indices.tolist():
                        next_beams.append((score+float(p[ix]),selected+[ix],self.state(reps[ix],state)))
                beams=sorted(next_beams,key=lambda x:-x[0])[:WIDTH]
            for score,selected,_ in beams:
                program=[]
                for op,args in shape:
                    bound=[]
                    for kind,value in args:
                        if kind=="pointer":
                            a=e["row"]["numbers"][selected[value]]
                            bound.append(dict(kind="source",record=a["record"],start=a["start"],end=a["end"]))
                        elif kind=="constant":bound.append(dict(kind="constant",value=value))
                        else:bound.append(dict(kind="step",index=value))
                    program.append(dict(op=op,args=bound))
                out.append(dict(template=tid,score=score,program=program))
        return sorted(out,key=lambda x:-x["score"])

def score_result(result,gold):
    if not result.get("arithmetic_verified"):return False
    r=result["result"]
    if r["type"]=="rational" and isinstance(gold,(int,float)):return abs(r["approximate"]-gold)<=5.000001e-6
    if r["type"]=="boolean" and isinstance(gold,str):return gold.casefold() in ("yes","no") and (gold.casefold()=="yes")==r["value"]
    return False
def support(r,out):
    ids={r["records"][s["record"]]["id"] for s in out.get("final_source_spans",[])}
    return sorted(ids),set(r["gold_support"]).issubset(ids) and ids.issubset(set(r["gold_support"])|{"question"})
def replay(rows,programs,filename):
    # Stream candidate JSONL to a file and keep per-item ordering. The
    # Rust replay's arithmetic validity, never gold, selects the first beam.
    path=OUT/(filename+"-inputs.jsonl");positions=[]
    with path.open("xb") as f:
        for i,(r,ps) in enumerate(zip(rows,programs,strict=True)):
            for j,p in enumerate(ps):
                f.write(json.dumps(dict(records=r["records"],program=p["program"]),ensure_ascii=False).encode()+b"\n");positions.append((i,j))
    dest=OUT/(filename+"-outputs.jsonl")
    with path.open("rb") as src,dest.open("xb") as stdout:
        subprocess.run([str(EXE)],stdin=src,stdout=stdout,stderr=subprocess.PIPE,check=True)
    output=[[] for _ in rows]
    with dest.open("rb") as f:
        for (i,j),line in zip(positions,f,strict=True):
            r=json.loads(line);assert r["semantic_verified"] is False and r["action_authorized"] is False
            output[i].append(dict(proposal=programs[i][j],raw=r))
    obs=[]
    for r,rs in zip(rows,output,strict=True):
        first=next((x for x in rs if x["raw"].get("arithmetic_verified")),None)
        correct=first is not None and score_result(first["raw"],r["gold_answer"])
        used,grounded=support(r,first["raw"]) if first else ([],False)
        obs.append(dict(id=r["id"],gold=r["gold_answer"],correct=correct,executed=first is not None,
            correct_with_gold_support=correct and grounded,used_records=used,selected=first,
            oracle_any_valid_beam=any(score_result(x["raw"],r["gold_answer"]) for x in rs),proposals=rs))
    return dict(rows=len(obs),executed=sum(o["executed"] for o in obs),correct=sum(o["correct"] for o in obs),
        correct_with_gold_support=sum(o["correct_with_gold_support"] for o in obs),beam_oracle=sum(o["oracle_any_valid_beam"] for o in obs)),obs

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=350);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST));prior=json.loads(checked(ROOT/"target/round65/compiler/results.json",PRIOR))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    sd=ROOT/"target/round63b/whole";sr=json.loads(checked(sd/"results.json",SPAN_REPORT));checked(sd/"weights.pt",sr["weights_sha256"])
    encoder=SpanGraph(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"whole")
    encoder.load_state_dict(torch.load(sd/"weights.pt",map_location="cpu",weights_only=True));encoder.eval()
    train=read(DIR/"train-text.jsonl",manifest["partitions"]["train"]["sha256"]);dev=read(DIR/"dev-text.jsonl",manifest["partitions"]["dev"]["sha256"])
    train=[r for r in train if r["eligible"] and raw_eligible(r)]
    shapes=sorted({template(r["program"])[0] for r in train},key=repr);index={s:i for i,s in enumerate(shapes)}
    labels=[template(r["program"]) for r in train]
    print("templates",len(shapes),"train",len(train),flush=True)
    data=capture(train+dev,encoder,mapping["vocab"]);tr=data[:len(train)];dv=data[len(train):]
    model=JointCompiler(len(shapes));opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    for step in range(a.steps):
        model.train();ix=rng.choice(len(tr),12,replace=False)
        loss=torch.stack([model.loss(tr[i],*labels[i],index) for i in ix]).mean()
        opt.zero_grad();loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%50==0:print("train",step+1,round(float(loss.detach()),4),flush=True)
    model.eval();OUT.mkdir(parents=True,exist_ok=False)
    w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));assert all(torch.isfinite(v).all().item() for v in model.state_dict().values())
    new=[model.proposals(e,shapes) if e else [] for e in dv]
    old=prior["observations"]["learned"];assert [r["id"] for r in dev]==[o["id"] for o in old]
    previous=[[dict(program=o["program"],score=0)] if o["program"] else [] for o in old]
    old_metrics,old_obs=replay(dev,previous,"prior")
    metrics,obs=replay(dev,new,"joint")
    metrics["recovered_vs65"]=sum(o["correct"] and not b["correct"] for o,b in zip(obs,old_obs,strict=True))
    metrics["regressed_vs65"]=sum(b["correct"] and not o["correct"] for o,b in zip(obs,old_obs,strict=True))
    metrics["gold_template_covered"]=sum(r["program"] is not None and template(r["program"])[0] in index for r in dev)
    report=dict(development_only=True,official_validation_read=False,official_test_read=False,promotion_eligible=False,seed=SEED,steps=a.steps,device="cpu",torch_version=torch.__version__,source_sha256=sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,span_report_sha256=SPAN_REPORT,span_weight_sha256=sr["weights_sha256"],prior_report_sha256=PRIOR,exe_sha256=sha(EXE.read_bytes()),weights_sha256=sha(w.read_bytes()),templates=shapes,beam_width=WIDTH,template_count=TEMPLATES,metrics=metrics,prior_metrics=old_metrics,observations=obs,prior_observations=old_obs,
        limitations=["Training-derived template inventory may exclude valid unseen programs.","Full source contexts enter candidate generation, but only raw scalar arithmetic is verified.","Changed encoder initialization (corrected QA-SRL split) and decoder; not a controlled single-change ablation.","Beam oracle is diagnostic; selected beam uses arithmetic validity and model likelihood, not gold."])
    dest=OUT/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print("prior",old_metrics,"joint",metrics,sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
