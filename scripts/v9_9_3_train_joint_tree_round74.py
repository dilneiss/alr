#!/usr/bin/env python3
"""Joint proposal + whole-program verifier, using corrected QA-SRL/UD graph.

Only human annotated FinQA training programs supervise the joint decoder.
A hard negative has a changed operation or bound argument and a different
exact result, not a human-verified semantic contradiction. No benchmark gold
enters the search. This model is portable to the Rust CPU research runtime.
"""
import argparse,collections,json,math,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
import v9_9_3_train_joint_numeric_program_round66 as joint
from v9_9_3_train_program_tree_round67 import gold_program,negatives
from v9_9_3_export_native_graph_round73 import load,MODEL_SHA,MAP_SHA,SPLIT_SHA
from v9_9_3_freeze_numeric_programs_round65 import OPS,CONSTANTS
ROOT=joint.ROOT
OUT=ROOT/"target/round74"
SEED=109
WIDTH=12
STOP=len(OPS)
D=64

@torch.no_grad()
def features(e):
    q=e["q"];ctx=e["ctx"];mask=e["mask"]
    sim=3*torch.einsum("qd,ntd->nqt",F.normalize(q,dim=-1),F.normalize(ctx,dim=-1))+2*e["exact"]
    qc=sim.masked_fill(~mask[:,None],-1e4).softmax(-1)
    cq=sim.softmax(1)
    a=(qc@ctx).mean(1)
    b=(cq.transpose(1,2)@q*mask[:,:,None]).sum(1)/mask.sum(1)[:,None]
    mean=(ctx*mask[:,:,None]).sum(1)/mask.sum(1)[:,None]
    return dict(row=e["row"],q=q.mean(0),n=torch.cat((e["center"],mean,a,b,e["numeric"]),-1))

class JointTree(nn.Module):
    def __init__(self):
        super().__init__()
        self.q=nn.Linear(128,D)
        self.num=nn.Linear(518+D,D)
        self.attention=nn.Linear(D,1)
        self.init=nn.Linear(D*2,D)
        self.constants=nn.Embedding(len(CONSTANTS),D)
        self.ops=nn.Embedding(len(OPS),16)
        self.operation=nn.Linear(D,len(OPS)+1)
        self.left=nn.Linear(D+16,D)
        self.right=nn.Linear(D*2+16,D)
        self.compose=nn.Linear(D*4+16,D)
        self.update=nn.Linear(D*2,D)
        self.local=nn.Linear(D,1)
        self.final=nn.Linear(D*3,1)
    def begin(self,e):
        q=self.q(e["q"]).tanh()
        n=self.num(torch.cat((e["n"],q.expand(len(e["n"]),-1)),-1)).tanh()
        a=(n*self.attention(n).softmax(0)).sum(0)
        return q,self.init(torch.cat((q,a))).tanh(),torch.cat((n,self.constants.weight),0)
    def nodes(self,base,mem):return torch.cat((base,torch.stack(mem)),0) if mem else base
    def left_scores(self,state,c,op):return c@self.left(torch.cat((state,self.ops.weight[op])))/8
    def right_scores(self,state,c,op,a):return c@self.right(torch.cat((state,self.ops.weight[op],a)))/8
    def step(self,q,state,op,a,b):
        if OPS[op] in ("add","multiply"):x,y=a+b,(a-b).abs()
        else:x,y=a,b
        v=self.compose(torch.cat((q,x,y,a*b,self.ops.weight[op]))).tanh()
        return self.update(torch.cat((state,v))).tanh(),v
    def complete(self,q,state,mem):
        return self.final(torch.cat((q,state,mem[-1]))).squeeze()+self.local(torch.stack(mem)).mean()
    def loss(self,e,p,neg):
        q,state,base=self.begin(e);n=len(e["row"]["numbers"]);mem=[];loss=[]
        def ix(a):
            if a["kind"]=="number":return a["pointers"]
            if a["kind"]=="constant":return [n+CONSTANTS.index(a["value"])]
            return [len(base)+a["index"]]
        for s in e["row"]["program"]:
            op=OPS.index(s["op"]);c=self.nodes(base,mem);a,b=map(ix,s["args"])
            av,bv=c[a].mean(0),c[b].mean(0)
            loss.append(F.cross_entropy(self.operation(state)[None],torch.tensor([op])))
            loss.append(-torch.logsumexp(self.left_scores(state,c,op).log_softmax(0)[a],0))
            loss.append(-torch.logsumexp(self.right_scores(state,c,op,av).log_softmax(0)[b],0))
            state,v=self.step(q,state,op,av,bv);mem.append(v)
        if e["row"]["program"][-1]["op"]!="greater":loss.append(F.cross_entropy(self.operation(state)[None],torch.tensor([STOP])))
        scores=torch.stack([self.score(e,z) for z in [p]+neg])
        contrast=-scores.log_softmax(0)[0] if neg else scores[0]*0
        return torch.stack(loss).mean()+contrast
    def score(self,e,p):
        q,state,base=self.begin(e);n=len(e["row"]["numbers"]);mem=[]
        for op,args in p:
            c=self.nodes(base,mem)
            ix=lambda a:a[1] if a[0]=="pointer" else n+CONSTANTS.index(a[1]) if a[0]=="constant" else len(base)+a[1]
            state,v=self.step(q,state,OPS.index(op),c[ix(args[0])],c[ix(args[1])]);mem.append(v)
        return self.complete(q,state,mem)
    @torch.no_grad()
    def propose(self,e):
        q,state,base=self.begin(e);n=len(e["row"]["numbers"])
        active=[(0.,state,[],[])];finished=[]
        def finish(logprob,state,mem,p):
            # A complete tree is scored by the jointly trained verifier.
            finished.append((float(self.complete(q,state,mem)),logprob,p))
        for depth in range(7):
            nxt=[]
            for lp,state,mem,p in active:
                z=self.operation(state).log_softmax(0)
                if depth:finish(lp+float(z[STOP]),state,mem,p)
                if depth==6:continue
                c=self.nodes(base,mem)
                for op in sorted(range(STOP),key=lambda i:(-float(z[i]),i))[:3]:
                    a=self.left_scores(state,c,op).log_softmax(0)
                    for i in sorted(range(len(c)),key=lambda i:(-float(a[i]),i))[:4]:
                        b=self.right_scores(state,c,op,c[i]).log_softmax(0)
                        for j in sorted(range(len(c)),key=lambda j:(-float(b[j]),j))[:4]:
                            st,v=self.step(q,state,op,c[i],c[j])
                            score=lp+float(z[op])+float(a[i])+float(b[j])
                            tree=p+[(op,i,j)];new=mem+[v]
                            if OPS[op]=="greater":finish(score,st,new,tree)
                            else:nxt.append((score,st,new,tree))
            active=sorted(nxt,key=lambda x:-x[0])[:WIDTH]
            if not active:break
        def arg(i):
            if i<n:
                a=e["row"]["numbers"][i];return dict(kind="source",record=a["record"],start=a["start"],end=a["end"])
            if i<len(base):return dict(kind="constant",value=CONSTANTS[i-n])
            return dict(kind="step",index=i-len(base))
        finished.sort(key=lambda x:(-x[0],-x[1]))
        # Retain all distinct proposals, compare first valid by verifier and
        # likelihood separately. No gold influences selection.
        return [dict(score=s,likelihood=l,program=[dict(op=OPS[o],args=[arg(i),arg(j)]) for o,i,j in p]) for s,l,p in finished[:WIDTH*2]]

def export(model):
    tensors={n:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for n,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    p=OUT/"verifier.json"
    with p.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-PROGRAM-1",graph_sha256="996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29",tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    return p
def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=480);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    OUT.mkdir(parents=True,exist_ok=False)
    m=json.loads(joint.checked(joint.DIR/"manifest.json",joint.MANIFEST))
    tr=joint.read(joint.DIR/"train-text.jsonl",m["partitions"]["train"]["sha256"])
    dv=joint.read(joint.DIR/"dev-text.jsonl",m["partitions"]["dev"]["sha256"])
    tr=[r for r in tr if r["eligible"] and joint.raw_eligible(r)]
    mapping,graph=load();captured=joint.capture(tr+dv,graph,mapping["vocab"])
    examples=[features(e) if e else None for e in captured];del captured
    train,dev=examples[:len(tr)],examples[len(tr):]
    model=JointTree();opt=torch.optim.AdamW(model.parameters(),lr=.0008,weight_decay=.01);rng=np.random.default_rng(SEED);count=0
    for i in range(a.steps):
        model.train();loss=[]
        for j in rng.choice(len(train),12,replace=False):
            e=train[j];gold=gold_program(e["row"],rng);pool=negatives(e["row"],gold,rng)
            neg=[pool[k] for k in rng.choice(len(pool),min(6,len(pool)),replace=False)] if pool else []
            count+=len(neg);loss.append(model.loss(e,gold,neg))
        v=torch.stack(loss).mean();opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (i+1)%60==0:print("fit",i+1,float(v.detach()),flush=True)
    w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));model.eval()
    artifact=export(model)
    print("exported",joint.sha(artifact.read_bytes()),flush=True)
    # Persist development features and references to enable exact parity
    # without recomputing contextual embeddings.
    torch.save([None if e is None else {"q":e["q"],"n":e["n"]} for e in dev],OUT/"dev-features.pt")
    proposals=[]
    for i,e in enumerate(dev):
        proposals.append(model.propose(e) if e else [])
        if i%50==0:print("propose",i,len(dev),flush=True)
    with (OUT/"proposals.json").open("x",encoding="utf8") as f:json.dump(proposals,f,sort_keys=True)
    joint.OUT=OUT
    metrics,obs=joint.replay(dv,proposals,"joint-verifier")
    old=json.loads(joint.checked(ROOT/"target/round66/joint-program/results.json","f006fc9fc024a5e0ba8e3851b9feeb005d0213422eac007e8c4390cbfde6df88"))["observations"]
    metrics["recovered_vs66"]=sum(o["correct"] and not b["correct"] for o,b in zip(obs,old,strict=True))
    metrics["regressed_vs66"]=sum(b["correct"] and not o["correct"] for o,b in zip(obs,old,strict=True))
    report=dict(development_only=True,promotion_eligible=False,seed=SEED,steps=a.steps,train_rows=len(tr),contrast_count=count,source_sha256=joint.sha(Path(__file__).read_bytes()),manifest_sha256=joint.MANIFEST,graph_source_sha256=MODEL_SHA,graph_mapping_sha256=MAP_SHA,qasrl_split_sha256=SPLIT_SHA,weights_sha256=joint.sha(w.read_bytes()),export_sha256=joint.sha(artifact.read_bytes()),metrics=metrics,observations=obs,limitations=["No independent human semantic negatives for program mutations.","Not full semantic proof verification.","FinQA development exposed before this round.","No native integration claimed until parity."])
    with (OUT/"results.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True,ensure_ascii=False)
    print(metrics,flush=True)
if __name__=="__main__":main()
