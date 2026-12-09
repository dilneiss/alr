#!/usr/bin/env python3
"""Learn executable prefix programs, not document labels.

A: source pointer decoder, trained on weakly anchored formula annotations.
B: abstract formula compiler with learned slot binding and within-story
predicate/constant contrastive supervision. Both consume raw text alone at
inference; neither output is a verified natural-language proposition.
"""
from __future__ import annotations
import argparse, collections, json, math, random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_role_relation_round54 import ArcParser, ROOT, ROLE_FREEZE, OUT, checked, grams, MAX_GRAMS
from v9_9_3_freeze_propositions_round59 import words,sha,DIR

MANIFEST="6685161e0b3a39e890e5ea05583c2da6272fb854716fcb93b52ed501bcb94198"
FIXED=["pad","bos","eos","all","some","not","and","or","xor","imp","iff","a1","a2","a3","v0","v1","v2"]+[f"s{i}" for i in range(8)]+[f"k{i}" for i in range(8)]
VOCAB=FIXED+[f"p{i}" for i in range(64)]
IDS={v:i for i,v in enumerate(VOCAB)}
BASE=len(FIXED)
MAX_PROGRAM=64
OPS={"not":1,"all":1,"some":1,"and":2,"or":2,"xor":2,"imp":2,"iff":2}

def abstract(ast):
    tables={"p":{},"c":{}}
    def slot(k,v):
        table=tables[k]
        if v not in table:table[v]=len(table)
        if table[v]>=8:raise ValueError("too many slots")
        return ("s" if k=="p" else "k")+str(table[v])
    def walk(n):
        if n[0]=="atom":
            return [f"a{len(n[2])}",slot("p",n[1])]+[f"v{v}" if k=="v" else slot("c",v) for k,v in n[2]]
        return [n[0]]+[t for a in n[1:] for t in walk(a)]
    p=walk(ast)
    if len(p)>MAX_PROGRAM:raise ValueError("long")
    return p,{("s" if k=="p" else "k")+str(v):(k,n) for k,tab in tables.items() for n,v in tab.items()}

def read_rows(path,digest):
    return [json.loads(l) for l in checked(path,digest).splitlines()]

def load(split,manifest):
    return read_rows(DIR/f"{split}-sentences.jsonl",manifest["partitions"][f"{split}-sentences"]["sha256"])

def make_examples(rows,kind,wordmap):
    result=[]
    for r in rows:
        if "ast" not in r or len(words(r["text"]))>64:continue
        try:
            abstract_prog,slots=abstract(r["ast"])
        except ValueError:continue
        prog=r["program"] if kind=="pointer" else abstract_prog
        if prog is None:continue
        anchor={(b["kind"],b["symbol"]):b["token"] for b in r["bindings"]}
        ts=words(r["text"])
        result.append(dict(row=r,program=prog,abstract=abstract_prog,slots=slots,
            anchors={k:anchor[v] for k,v in slots.items() if v in anchor},
            words=[2]+[wordmap.get(t[0].casefold(),1) for t in ts],
            chars=[[0]*MAX_GRAMS]+[grams(t[0]) for t in ts]))
    return result

def batch(examples,indices,device):
    rows=[examples[i] for i in indices];n=len(rows)
    length=max(len(r["words"]) for r in rows);outlen=max(len(r["program"]) for r in rows)+1
    w=torch.zeros(n,length,dtype=torch.long);c=torch.zeros(n,length,MAX_GRAMS,dtype=torch.long)
    mask=torch.zeros(n,length,dtype=torch.bool);y=torch.full((n,outlen),-100,dtype=torch.long)
    for i,r in enumerate(rows):
        m=len(r["words"]);w[i,:m]=torch.tensor(r["words"]);c[i,:m]=torch.tensor(r["chars"]);mask[i,:m]=True
        y[i,:len(r["program"])+1]=torch.tensor([IDS[t] for t in r["program"]]+[IDS["eos"]])
    return rows,w.to(device),c.to(device),mask.to(device),y.to(device)

class Compiler(nn.Module):
    def __init__(self,encoder,kind):
        super().__init__();self.encoder=encoder;self.kind=kind
        self.token=nn.Embedding(len(VOCAB),48)
        self.key=nn.Linear(128,96);self.value=nn.Linear(128,96)
        self.initial=nn.Linear(128,96)
        self.query=nn.Linear(96,96)
        self.cell=nn.GRUCell(48+96,96)
        self.fixed=nn.Linear(192,BASE)
        self.ptr=nn.Linear(192,96)
        self.slot=nn.Sequential(nn.Linear(192,96),nn.GELU(),nn.Linear(96,64))
        self.anchor=nn.Linear(64,96)
    def encode(self,w,c,mask):
        p=self.encoder
        chars=p.char(c).sum(2)/(c!=0).sum(2,keepdim=True).clamp_min(1)
        lang=p.language(torch.zeros(w.shape[0],dtype=torch.long,device=w.device))[:,None,:].expand(-1,w.size(1),-1)
        ws=p.word(w)
        if self.training:ws=ws.masked_fill((torch.rand(w.shape,device=w.device)<.10)[:,:,None],0)
        x=p.drop(torch.cat((ws,chars,lang),-1))
        packed=nn.utils.rnn.pack_padded_sequence(x,mask.sum(1).cpu(),batch_first=True,enforce_sorted=False)
        h,_=p.context(packed);h,_=nn.utils.rnn.pad_packed_sequence(h,batch_first=True,total_length=w.size(1))
        # Directed syntactic context is learned initialization; gold syntax
        # is not supplied on FOLIO. The same encoder was trained on 10,591 UD rows.
        d,g=p.dep(h),p.gov(h)
        arcs=(d@p.arc)@g.transpose(1,2)+p.root_bias(g).transpose(1,2)
        arcs=arcs.masked_fill(~mask[:,None,:],-1e4)
        arcs=arcs.masked_fill(torch.eye(w.size(1),dtype=torch.bool,device=w.device)[None],-1e4)
        h=h+.5*(arcs.softmax(-1)@h)
        m=mask.clone();m[:,0]=False
        mean=(h*m[:,:,None]).sum(1)/m.sum(1,keepdim=True).clamp_min(1)
        return self.key(h[:,1:]),self.value(h[:,1:]),m[:,1:],self.initial(mean).tanh()
    def step(self,prev,state,key,value,mask):
        att=(key*self.query(state)[:,None]).sum(-1)/math.sqrt(96)
        ctx=(att.masked_fill(~mask,-1e4).softmax(-1)[:,:,None]*value).sum(1)
        state=self.cell(torch.cat((self.token(prev),ctx),-1),state)
        features=torch.cat((state,ctx),-1)
        fixed=self.fixed(features);ptr=(key*self.ptr(features)[:,None]).sum(-1)/math.sqrt(96)
        ptr=ptr.masked_fill(~mask,-1e4);ptr=F.pad(ptr,(0,64-ptr.size(1)),value=-1e4)
        if self.kind=="abstract":
            ptr=ptr*0-1e4
        else:
            fixed=fixed.clone();fixed[:,IDS["s0"]:]=-1e4
        logits=torch.cat((fixed,ptr),-1)
        slot=self.slot(features);anchor=(key*self.anchor(slot)[:,None]).sum(-1)/math.sqrt(96)
        anchor=anchor.masked_fill(~mask,-1e4)
        return logits,state,slot,anchor
    def forward(self,w,c,mask,y,rows):
        key,value,m,state=self.encode(w,c,mask)
        prev=torch.full((len(rows),),IDS["bos"],device=w.device,dtype=torch.long)
        logits=[];anchors=[];emb=[];meta=[]
        seen=[set() for _ in rows]
        for i in range(y.size(1)):
            z,state,slots,pointer=self.step(prev,state,key,value,m);logits.append(z)
            if self.kind=="abstract":
                for j,r in enumerate(rows):
                    if i>=len(r["program"]):continue
                    t=r["program"][i]
                    if t not in r["slots"] or t in seen[j]:continue
                    seen[j].add(t);emb.append(slots[j]);meta.append((r["row"]["story"],r["slots"][t]))
                    if t in r["anchors"]:
                        anchors.append(F.cross_entropy(pointer[j:j+1],torch.tensor([r["anchors"][t]],device=w.device)))
            prev=y[:,i].clamp_min(0)
        loss=F.cross_entropy(torch.stack(logits,1).transpose(1,2),y)
        if anchors:loss=loss+.5*torch.stack(anchors).mean()
        if len(emb)>1:
            vectors=F.normalize(torch.stack(emb),dim=-1)
            sim=vectors@vectors.T/.15
            same_story=torch.tensor([[a[0]==b[0] and a[1][0]==b[1][0] for b in meta] for a in meta],device=w.device)
            same=torch.tensor([[a==b for b in meta] for a in meta],device=w.device)
            diagonal=torch.eye(len(meta),dtype=torch.bool,device=w.device)
            eligible=same_story&~diagonal;positives=same&eligible
            valid=positives.any(1)&(eligible&~positives).any(1)
            if valid.any():
                score=sim.masked_fill(~eligible,-1e4)
                pos=score.masked_fill(~positives,-1e4)
                loss=loss+.25*(torch.logsumexp(score[valid],1)-torch.logsumexp(pos[valid],1)).mean()
        return loss

def allowed(stack,kind,n,seen):
    if not stack:return [IDS["eos"]]
    typ,depth=stack[-1]
    if typ=="f":
        return [IDS[t] for t in ["not","and","or","xor","imp","iff","a1","a2","a3"]+(["all","some"] if depth<3 else [])]
    if typ=="p":
        return list(range(BASE,BASE+n)) if kind=="pointer" else [IDS[f"s{i}"] for i in range(min(8,len(seen["s"])+1))]
    return [IDS[f"v{i}"] for i in range(depth)]+(list(range(BASE,BASE+n)) if kind=="pointer" else [IDS[f"k{i}"] for i in range(min(8,len(seen["k"])+1))])

def advance(stack,token,seen):
    typ,depth=stack.pop()
    if token.startswith(("s","k")) and token[1:].isdigit():seen[token[0]].add(token)
    if typ!="f":return
    if token in OPS:
        new=depth+int(token in ("all","some"))
        stack.extend([("f",new)]*OPS[token])
    elif token in ("a1","a2","a3"):
        stack.extend([("t",depth)]*int(token[1]));stack.append(("p",depth))
    else:raise ValueError("grammar")

@torch.no_grad()
def decode(model,text,wordmap,device):
    ts=words(text)
    if not 1<=len(ts)<=64:return None
    w=torch.tensor([[2]+[wordmap.get(t[0].casefold(),1) for t in ts]],device=device)
    c=torch.tensor([[[0]*MAX_GRAMS]+[grams(t[0]) for t in ts]],device=device)
    m=torch.ones_like(w,dtype=torch.bool)
    key,val,mask,state=model.encode(w,c,m)
    prev=torch.tensor([IDS["bos"]],device=device);stack=[("f",0)];seen={"s":set(),"k":set()}
    program=[];bound={};vectors={};score=0.
    for _ in range(MAX_PROGRAM+1):
        z,state,slot,anchor=model.step(prev,state,key,val,mask)
        ids=allowed(stack,model.kind,len(ts),seen)
        if not ids:return None
        probs=z[0,ids].log_softmax(0);j=int(probs.argmax());idx=ids[j];t=VOCAB[idx];score+=float(probs[j])
        if t=="eos":break
        if t.startswith(("s","k")) and t[1:].isdigit() and t not in bound:
            bound[t]=int(anchor[0].argmax());vectors[t]=F.normalize(slot[0],dim=0).cpu().tolist()
        program.append(t);advance(stack,t,seen);prev=torch.tensor([idx],device=device)
    else:return None
    if stack:return None
    executable=[f"p{bound[t]}" if t in bound else t for t in program]
    if model.kind=="abstract":
        for role in ("s","k"):
            surfaces=[ts[i][0].casefold() for t,i in bound.items() if t.startswith(role)]
            if len(set(surfaces))!=len(surfaces):executable=None;break
    return dict(program=program,executable=executable,bindings={t:dict(token=i,range=list(ts[i][1:]),surface=ts[i][0]) for t,i in bound.items()},vectors=vectors,log_score=score)

def metrics(rows,model,wordmap,device):
    output=[];all_count=len(rows);anchored=0;anchor_exact=0;abstract_n=abstract_exact=valid=0
    train_symbols=set() # calculated by caller, not used at inference
    for r in rows:
        pred=decode(model,r["text"],wordmap,device)
        gold=r["program"];a=None;slots={}
        if "ast" in r:
            try:a,slots=abstract(r["ast"])
            except ValueError:pass
        def strip_ptr(program):
            # Convert pointer program to local typed slots; position in
            # predicate vs constant context determines symbol namespace.
            if not program:return None
            stack=[("f",0)];seen={"s":set(),"k":set()};tables={"s":{},"k":{}};result=[]
            try:
                for token in program:
                    typ,_=stack[-1]
                    if token.startswith("p") and token[1:].isdigit():
                        role="s" if typ=="p" else "k"
                        table=tables[role];table.setdefault(token,len(table));token=role+str(table[token])
                    result.append(token);advance(stack,token,seen)
                return result if not stack else None
            except (ValueError,IndexError):return None
        if pred:
            valid+=pred["executable"] is not None
        actual_abstract=None if pred is None else pred["program"] if model.kind=="abstract" else strip_ptr(pred["program"])
        if a is not None:abstract_n+=1;abstract_exact+=actual_abstract==a
        if gold is not None:anchored+=1;anchor_exact+=pred is not None and pred["executable"]==gold
        output.append(dict(id=r["id"],story=r["story"],gold_abstract=a,abstract_correct=a is not None and actual_abstract==a,gold_program=gold,anchored_correct=gold is not None and pred is not None and pred["executable"]==gold,prediction=pred,slots={k:list(v) for k,v in slots.items()}))
    return dict(rows=all_count,parseable_gold=abstract_n,valid_executable=valid,abstract_exact=abstract_exact,anchor_gold=anchored,anchored_exact=anchor_exact),output

def fit(model,train,seed,epochs,device):
    rng=np.random.default_rng(seed);model.to(device)
    opt=torch.optim.AdamW(model.parameters(),lr=.0015,weight_decay=.01)
    groups=collections.defaultdict(list)
    for i,r in enumerate(train):groups[r["row"]["story"]].append(i)
    for epoch in range(epochs):
        model.train();losses=[]
        order=rng.permutation(list(groups.keys())).tolist()
        # Preserve story groups in a batch for same-symbol contrast.
        bucket=[]
        for i in order:
            group=rng.permutation(groups[i]).tolist()
            for start in range(0,len(group),24):
                part=group[start:start+24]
                if bucket and len(bucket)+len(part)>32:
                    rows,w,c,m,y=batch(train,bucket,device);opt.zero_grad();loss=model(w,c,m,y,rows);loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step();losses.append(float(loss.detach()));bucket=[]
                bucket+=part
        if bucket:
            rows,w,c,m,y=batch(train,bucket,device);opt.zero_grad();loss=model(w,c,m,y,rows);loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step();losses.append(float(loss.detach()))
        print(model.kind,seed,epoch+1,round(sum(losses)/len(losses),5),flush=True)
    return model.eval()

def main():
    p=argparse.ArgumentParser();p.add_argument("--kind",choices=("pointer","abstract"),required=True);p.add_argument("--seed",type=int,default=101);p.add_argument("--epochs",type=int,default=12);a=p.parse_args()
    if a.seed not in (101,104) or not 1<=a.epochs<=40:raise ValueError("budget")
    # CPU-only fitting avoids CUDA teardown failure seen in rounds 54–57.
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(a.seed);random.seed(a.seed)
    device="cpu"
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE))
    mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    wpath=role/f"seed-{frozen['selected']}.pt";checked(wpath,frozen["weights"][frozen["selected"]])
    train_rows=load("train",manifest);dev=load("dev",manifest)
    train=make_examples(train_rows,a.kind,mapping["vocab"])
    parser=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]))
    parser.load_state_dict(torch.load(wpath,map_location="cpu",weights_only=True))
    out=ROOT/f"target/round59/{a.kind}-{a.seed}";out.mkdir(parents=True,exist_ok=False)
    model=fit(Compiler(parser,a.kind),train,a.seed,a.epochs,device)
    weight=out/"weights.pt";torch.save(model.state_dict(),weight)
    score,obs=metrics(dev,model,mapping["vocab"],device)
    # Unseen annotated symbols are diagnostic only, never inference inputs.
    names={(b["kind"],b["symbol"]) for r in train_rows for b in r["bindings"]}
    novel=[o for o in obs if o["gold_abstract"] is not None and any(tuple(v) not in names for v in o["slots"].values())]
    score["unseen_symbol_rows"]=len(novel);score["unseen_symbol_abstract_exact"]=sum(o["abstract_correct"] for o in novel)
    report=dict(development_only=True,official_validation_read=False,promotion_eligible=False,kind=a.kind,seed=a.seed,epochs=a.epochs,device=device,torch_version=torch.__version__,training_examples=len(train),manifest_sha256=MANIFEST,source_sha256=sha(Path(__file__).read_bytes()),init_sha256=frozen["weights"][frozen["selected"]],mapping_sha256=frozen["mapping_sha256"],weights_sha256=sha(weight.read_bytes()),metrics=score,observations=obs,
        limitations=["Pointer anchoring is weak and single-token; predicted AST and identity links are unverified hypotheses.","Gold formulas are human-authored; exact program match is not independent factual equivalence.","FOLIO development is English; no bilingual or open-document qualification."])
    dest=out/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    # Verify weights through a fresh CPU model before normal process exit.
    state=torch.load(weight,map_location="cpu",weights_only=True)
    if not all(torch.isfinite(t).all().item() for t in state.values()):raise ValueError("nonfinite")
    model.load_state_dict(state)
    print("result",score,sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
