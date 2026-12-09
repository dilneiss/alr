#!/usr/bin/env python3
"""Counterfactual structured program selection, not document classification.

Learn to distinguish human-annotated formula structure from executable
local edits on training sentences. On development, candidate edits are
generated only from the frozen compiler's own program, never gold.
Structural mismatch is not claimed to be semantic contradiction.
"""
import collections,json,random,subprocess
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_proposition_compiler_round59 import (
    Compiler,ArcParser,ROOT,DIR,MANIFEST,ROLE_FREEZE,checked,sha,words,grams,MAX_GRAMS,IDS,VOCAB,
    abstract,load,allowed,advance,MAX_PROGRAM
)
from v9_9_3_train_symbol_linker_round61 import Linker,candidates,partitions,payload,summary,GOLD

REPORT="60c38b85c36f10405d9b4261f39556cd3a2aa7db01780ddfc6ad709120178bec"
LINK="e59425ff8daedab21b755cb4a21a5e863a957a97559a2b8f06193bb45c64909e"
OUT=ROOT/"target/round62/program-verification"
SEED=107
BINARY=("and","or","xor","imp","iff")
UNARY=("all","some","not")

def canonical(p):
    tabs={"s":{},"k":{}}
    return [t[0]+str(tabs[t[0]].setdefault(t,len(tabs[t[0]]))) if t.startswith(("s","k")) and t[1:].isdigit() else t for t in p]
def valid(p):
    if len(p)>MAX_PROGRAM:return False
    stack=[("f",0)];seen={"s":set(),"k":set()}
    try:
        for t in p:
            if not stack or IDS[t] not in allowed(stack,"abstract",64,seen):return False
            advance(stack,t,seen)
        return not stack
    except (ValueError,KeyError,IndexError):return False
def mutate(p):
    # Edits are typed and preserve closed variable scope. Distinct
    # structure does not necessarily imply logical inequivalence.
    out=[]
    def add(q):
        q=canonical(q)
        if q!=p and valid(q) and q not in out:out.append(q)
    add(["not"]+p)
    i=0
    def visit():
        nonlocal i
        start=i;op=p[i];i+=1
        if op in UNARY:
            if op=="not":add(p[:start]+p[start+1:])
            else:add(p[:start]+["some" if op=="all" else "all"]+p[start+1:])
            visit()
        elif op in BINARY:
            for alt in BINARY:
                if alt!=op:add(p[:start]+[alt]+p[start+1:])
            left=i;visit();middle=i;visit()
            if op=="imp":add(p[:left]+p[middle:i]+p[left:middle]+p[i:])
        else:
            n=int(op[1]);i+=1
            for k in range(n-1):
                if p[i+k]!=p[i+k+1]:
                    q=p.copy();q[i+k],q[i+k+1]=q[i+k+1],q[i+k];add(q)
            i+=n
        return start,i
    if valid(p):
        visit()
    return out

@torch.no_grad()
def encode(model,text,wordmap):
    ts=words(text)
    if not 1<=len(ts)<=64:return None
    w=torch.tensor([[2]+[wordmap.get(t[0].casefold(),1) for t in ts]])
    c=torch.tensor([[[0]*MAX_GRAMS]+[grams(t[0]) for t in ts]])
    key,value,mask,state=model.encode(w,c,torch.ones_like(w,dtype=torch.bool))
    return (key[0],value[0],state,ts)

class Verifier(nn.Module):
    def __init__(self):
        super().__init__()
        self.token=nn.Embedding(len(VOCAB),64)
        self.context=nn.GRU(64,48,batch_first=True,bidirectional=True)
        self.query=nn.Linear(96,96)
        self.combine=nn.Sequential(nn.Linear(96*4,96),nn.GELU(),nn.Linear(96,48))
        self.out=nn.Sequential(nn.Linear(96,48),nn.GELU(),nn.Linear(48,1))
    def forward(self,key,value,mask,program,pmask):
        packed=nn.utils.rnn.pack_padded_sequence(self.token(program),pmask.sum(1).cpu(),batch_first=True,enforce_sorted=False)
        h,_=self.context(packed);h,_=nn.utils.rnn.pad_packed_sequence(h,batch_first=True,total_length=program.size(1))
        attention=(self.query(h)@key.transpose(1,2)/96**.5).masked_fill(~mask[:,None,:],-1e4).softmax(-1)
        ctx=attention@value
        f=self.combine(torch.cat((h,ctx,h-ctx,h*ctx),-1))
        mean=(f*pmask[:,:,None]).sum(1)/pmask.sum(1,keepdim=True)
        weak=f.masked_fill(~pmask[:,:,None],1e4).amin(1)
        return self.out(torch.cat((mean,weak),-1)).squeeze(-1)

def batch(items):
    n=len(items);l=max(len(k) for k,v,p in items);m=max(len(p) for k,v,p in items)
    key=torch.zeros(n,l,96);value=torch.zeros_like(key);mask=torch.zeros(n,l,dtype=torch.bool)
    prog=torch.zeros(n,m,dtype=torch.long);pmask=torch.zeros(n,m,dtype=torch.bool)
    for i,(k,v,p) in enumerate(items):
        key[i,:len(k)]=k;value[i,:len(v)]=v;mask[i,:len(k)]=True
        prog[i,:len(p)]=torch.tensor([IDS[t] for t in p]);pmask[i,:len(p)]=True
    return key,value,mask,prog,pmask

@torch.no_grad()
def bind_program(model,encoded,program):
    key,value,state,ts=encoded;key=key[None];value=value[None];mask=torch.ones(1,len(ts),dtype=torch.bool)
    prev=torch.tensor([IDS["bos"]]);bound={};vectors={}
    for t in program:
        _,state,slot,anchor=model.step(prev,state,key,value,mask)
        if t.startswith(("s","k")) and t[1:].isdigit() and t not in bound:
            i=int(anchor[0].argmax());bound[t]=dict(token=i,range=list(ts[i][1:]),surface=ts[i][0]);vectors[t]=F.normalize(slot[0],dim=0).tolist()
        prev=torch.tensor([IDS[t]])
    executable=[f"p{bound[t]['token']}" if t in bound else t for t in program]
    for role in ("s","k"):
        surfaces=[b["surface"].casefold() for t,b in bound.items() if t.startswith(role)]
        if len(surfaces)!=len(set(surfaces)):executable=None
    return dict(program=program,executable=executable,bindings=bound,vectors=vectors)

def main():
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST));report=json.loads(checked(ROOT/"target/round59/abstract-104/results.json",REPORT))
    link=json.loads(checked(ROOT/"target/round61/symbol-linking/results.json",LINK))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",report["mapping_sha256"]))
    w=ROOT/"target/round59/abstract-104/weights.pt";checked(w,report["weights_sha256"])
    compiler=Compiler(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"abstract");compiler.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));compiler.eval()
    train=[]
    for r in load("train",manifest):
        if "ast" not in r:continue
        try:p,_=abstract(r["ast"])
        except ValueError:continue
        if not valid(p):continue
        enc=encode(compiler,r["text"],mapping["vocab"])
        if enc is None:continue
        neg=mutate(p)
        if neg:train.append((enc[0],enc[1],p,neg))
    print("training structures",len(train),"edits",sum(len(r[3]) for r in train),flush=True)
    rng=np.random.default_rng(SEED);verifier=Verifier();opt=torch.optim.AdamW(verifier.parameters(),lr=.001,weight_decay=.01)
    for step in range(350):
        items=[]
        for ix in rng.choice(len(train),24,replace=False):
            k,v,p,neg=train[ix];sample=rng.choice(len(neg),4,replace=len(neg)<4)
            items.extend([(k,v,p)]+[(k,v,neg[j]) for j in sample])
        opt.zero_grad();z=verifier(*batch(items)).reshape(24,5);loss=F.cross_entropy(z,torch.zeros(24,dtype=torch.long));loss.backward();nn.utils.clip_grad_norm_(verifier.parameters(),2.);opt.step()
        if (step+1)%70==0:print("verify",step+1,round(float(loss.detach()),4),flush=True)
    verifier.eval()
    OUT.mkdir(parents=True,exist_ok=False)
    weight=OUT/"verifier.pt";torch.save(verifier.state_dict(),weight);verifier.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True));assert all(torch.isfinite(v).all() for v in verifier.state_dict().values())
    dev={r["id"]:r for r in load("dev",manifest)}
    obs={r["id"]:r for r in report["observations"]};new={};details=[]
    with torch.no_grad():
        for id,row in dev.items():
            old=obs[id];prediction=old["prediction"];pred=None;count=0;gold_in=False
            if prediction:
                p=prediction["program"];cands=[p]+mutate(p)
                enc=encode(compiler,row["text"],mapping["vocab"])
                if enc:
                    scores=verifier(*batch([(enc[0],enc[1],q) for q in cands]));best=int(scores.argmax());pred=bind_program(compiler,enc,cands[best]);count=len(cands);gold_in=old["gold_abstract"] in cands
            correct=pred is not None and pred["program"]==old["gold_abstract"]
            anchor=pred is not None and old["gold_program"] is not None and pred["executable"]==old["gold_program"]
            new[id]=dict(id=id,prediction=pred)
            details.append(dict(id=id,correct=correct,old_correct=old["abstract_correct"],anchor_correct=anchor,old_anchor_correct=old["anchored_correct"],gold_in_candidates=gold_in,candidate_count=count,prediction=pred))
    parse_metrics=dict(n=len(details),correct=sum(r["correct"] for r in details),old_correct=sum(r["old_correct"] for r in details),
        recovered=sum(r["correct"] and not r["old_correct"] for r in details),regressed=sum(r["old_correct"] and not r["correct"] for r in details),
        anchored_correct=sum(r["anchor_correct"] for r in details),old_anchored_correct=sum(r["old_anchor_correct"] for r in details),
        candidate_oracle=sum(r["gold_in_candidates"] for r in details))
    print("parse",parse_metrics,flush=True)
    linker=Linker();lw=ROOT/"target/round61/symbol-linking/linker.pt";checked(lw,link["linker_weight_sha256"]);linker.load_state_dict(torch.load(lw,map_location="cpu",weights_only=True));linker.eval()
    cases=[json.loads(l) for l in checked(DIR/"dev-cases.jsonl",manifest["partitions"]["dev-cases"]["sha256"]).splitlines()]
    outputs={k:[] for k in ("exact_surface_partition","learned_partition","partition_agreement")};inputs={k:[] for k in outputs if k!="partition_agreement"};positions=[]
    for c in cases:
        got=candidates(c,dev,new)
        for k in outputs:outputs[k].append(dict(id=c["id"],gold=GOLD[c["gold"]],state="missing_program",correct=False))
        if got is None:continue
        slots,progs=got;part=partitions(slots,linker);positions.append(len(outputs["learned_partition"])-1)
        for kind,group in part.items():inputs[kind].append(payload(c,dev,slots,progs,group))
    exe=ROOT/"target/round61/proposition-program-v2.exe";exe_sha=sha(exe.read_bytes())
    for kind,rows in inputs.items():
        raw="".join(json.dumps(x,ensure_ascii=False)+"\n" for x in rows).encode();(OUT/(kind+"-inputs.jsonl")).write_bytes(raw)
        proc=subprocess.run([str(exe)],input=raw,capture_output=True,check=True);results=[json.loads(l) for l in proc.stdout.splitlines()];assert len(results)==len(positions)
        for pos,r in zip(positions,results,strict=True):
            assert r["semantic_verified"] is False and r["action_authorized"] is False
            o=outputs[kind][pos];s=r.get("states",[r["status"]])[0];o.update(state=s,correct=s==o["gold"],raw=r)
    for a,b,c in zip(*outputs.values(),strict=True):
        state=a["state"] if a["state"]==b["state"] else "partition_disagreement";c.update(state=state,correct=state==c["gold"])
    metrics={k:summary(v) for k,v in outputs.items()}
    for k,rows in outputs.items():
        before=link["observations"][k];assert [r["id"] for r in before]==[r["id"] for r in rows]
        metrics[k]["recovered_vs61"]=sum(r["correct"] and not b["correct"] for r,b in zip(rows,before));metrics[k]["regressed_vs61"]=sum(b["correct"] and not r["correct"] for r,b in zip(rows,before))
        metrics[k]["wrong_decisive"]=sum(not r["correct"] and r["state"] in ("true","false") for r in rows)
    result=dict(development_only=True,official_validation_read=False,promotion_eligible=False,seed=SEED,steps=350,source_sha256=sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,compiler_report_sha256=REPORT,linker_report_sha256=LINK,weight_sha256=sha(weight.read_bytes()),exe_sha256=exe_sha,training_structures=len(train),training_edits=sum(len(r[3]) for r in train),parse_metrics=parse_metrics,metrics=metrics,parse_observations=details,observations=outputs,
        limitations=["Structural contrastive edits can be logically equivalent; structural accuracy is not semantic certification.","Candidate generation starts from raw-text greedy compiler output; no gold candidate injection.","Two symbol partitions, not exhaustive alternatives. No production activation."])
    dest=OUT/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
    print("theories",metrics,sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
