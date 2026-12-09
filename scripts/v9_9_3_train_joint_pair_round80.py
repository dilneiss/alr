#!/usr/bin/env python3
"""Joint operation/argument-pair decoder with globally normalized actions.

A new learned interaction replaces sequential first/second operand selection.
Reuses frozen R77 training features, not development representations. The
complete-tree verifier is trained jointly on annotated programs and
wrong-result hard negatives. Partial supervision marginalizes all equivalent
annotated source pointers. No production or primary benchmark labels.
"""
import argparse,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
import v9_9_3_train_joint_numeric_program_round66 as joint
from v9_9_3_train_evidence_rank_round77 import EvidenceRank,DATA,MANIFEST
from v9_9_3_train_program_tree_round67 import gold_program,negatives,resolve_program
from v9_9_3_train_joint_tree_round74 import OPS,CONSTANTS,STOP
from v9_9_3_train_hard_program_round75 import GRAPH_SHA
OUT=joint.ROOT/"target/round80"
INIT_SHA="ca3a844f30dd2ac510447834b567949992fb48975c7d9cb7034b7b73c6566449"
CACHE_SHA="59934ca44df48c76a7c620a36e449f922cd1c7f4f5dbe9fb70de10ae75a948bd"
SEED=114
RANK=16

class JointPair(EvidenceRank):
    def __init__(self):
        super().__init__()
        self.pair_l=nn.Linear(64,RANK)
        self.pair_r=nn.Linear(64,RANK)
        self.pair_gate=nn.Linear(80,RANK)
        self.pair_right=nn.Linear(80,64)
        self.pair_context=nn.Linear(64,64)
        self.pair_query=nn.Linear(64,RANK)
        self.pair_key=nn.Linear(64,RANK)
        self.pair_value=nn.Linear(64,64)

    def begin(self,e):
        q=self.q(e["q"]).tanh()
        n=self.num(torch.cat((e["n"],q.expand(len(e["n"]),-1)),-1)).tanh()
        # Joint attention over all document mentions. No gold retrieval mask.
        attention=(self.pair_query(n)@self.pair_key(n).T/(RANK**.5)).softmax(-1)
        n=(n+self.pair_context(attention@self.pair_value(n))).tanh()
        a=(n*self.attention(n).softmax(0)).sum(0)
        return q,self.init(torch.cat((q,a))).tanh(),torch.cat((n,self.constants.weight),0)

    def actions(self,state,c,allow_stop):
        m=len(c)
        query=torch.cat((state.expand(len(OPS),-1),self.ops.weight),-1)
        a=self.left(query)@c.T/8
        b=self.pair_right(query)@c.T/8
        l=self.pair_l(c);r=self.pair_r(c);gate=self.pair_gate(query).tanh()
        interaction=torch.einsum("ir,or,jr->oij",l,gate,r)/(RANK**.5)
        prior=self.prior(c)
        logits=self.operation(state)
        z=logits[:STOP,None,None]+a[:,:,None]+b[:,None,:]+interaction+prior[None,:,None]+prior[None,None,:]
        # Commutative actions have one canonical orientation, but learned
        # scores are explicitly symmetric in the arguments.
        sym=torch.tensor([True,False,True,False,False],device=c.device)[:,None,None]
        z=torch.where(sym,(z+z.transpose(1,2))*.5,z)
        lower=torch.ones((m,m),dtype=torch.bool,device=c.device).tril(-1)
        z=z.masked_fill(sym&lower[None],float("-inf"))
        end=logits[STOP:STOP+1] if allow_stop else logits[STOP:STOP+1]*0+float("-inf")
        return torch.cat((z.flatten(),end)).log_softmax(0)

    def index(self,op,a,b,m):
        if op in (0,2) and a>b:a,b=b,a
        return op*m*m+a*m+b

    def ix(self,a,n,base):
        return a[1] if a[0]=="pointer" else n+CONSTANTS.index(a[1]) if a[0]=="constant" else len(base)+a[1]

    def tree_score(self,e,enc,p):
        q,state,base=enc;n=len(e["row"]["numbers"]);mem=[];lp=0.
        for op,args in p:
            c=self.nodes(base,mem);o=OPS.index(op);a,b=[self.ix(x,n,base) for x in args]
            z=self.actions(state,c,bool(mem))
            lp=lp+z[self.index(o,a,b,len(c))]
            state,v=self.step(q,state,o,c[a],c[b]);mem.append(v)
        if p[-1][0]!="greater":lp=lp+self.actions(state,self.nodes(base,mem),True)[-1]
        return self.complete(q,state,mem)+self.rank_log_scale.clamp(-4.,2.).exp()*lp/(len(p)+1)

    def joint_loss(self,e,p,negative):
        enc=self.begin(e);q,state,base=enc;n=len(e["row"]["numbers"]);mem=[];loss=[]
        def indices(a):
            return a["pointers"] if a["kind"]=="number" else [n+CONSTANTS.index(a["value"])] if a["kind"]=="constant" else [len(base)+a["index"]]
        for s in e["row"]["program"]:
            op=OPS.index(s["op"]);c=self.nodes(base,mem);a,b=map(indices,s["args"])
            z=self.actions(state,c,bool(mem))
            ids=sorted({self.index(op,i,j,len(c)) for i in a for j in b})
            loss.append(-torch.logsumexp(z[ids],0))
            state,v=self.step(q,state,op,c[a].mean(0),c[b].mean(0));mem.append(v)
        if p[-1][0]!="greater":loss.append(-self.actions(state,self.nodes(base,mem),True)[-1])
        scores=torch.stack([self.tree_score(e,enc,t) for t in [p]+negative])
        contrast=-scores.log_softmax(0)[0]
        return torch.stack(loss).mean()+contrast

def load_training():
    m=json.loads(joint.checked(DATA/"manifest.json",MANIFEST))
    rows=[r for r in joint.read(DATA/"train.jsonl",m["partitions"]["train"]["sha256"]) if r["eligible"] and joint.raw_eligible(r)]
    previous=joint.ROOT/"target/round77/evidence-rank"
    manifest=json.loads(joint.checked(previous/"capture-manifest.json",CACHE_SHA))
    old=json.loads(joint.checked(joint.DIR/"manifest.json",joint.MANIFEST))
    prev=[r for r in joint.read(joint.DIR/"train-text.jsonl",old["partitions"]["train"]["sha256"]) if r["eligible"] and joint.raw_eligible(r)]
    cache_file=joint.ROOT/"target/round75/joint-hard/train-features.pt"
    joint.checked(cache_file,manifest["reused_cache_sha256"])
    prior=torch.load(cache_file,map_location="cpu",weights_only=True)
    cache={r["id"]:dict(row=r,q=e["q"],n=e["n"]) for r,e in zip(prev,prior,strict=True)}
    for ch in manifest["chunks"]:
        file=previous/ch["path"];joint.checked(file,ch["sha256"])
        data=torch.load(file,map_location="cpu",weights_only=True);assert len(data)==ch["rows"]
        cache.update({e["row"]["id"]:e for e in data})
    assert [r["id"] for r in rows]==manifest["train_ids"]
    return [cache[r["id"]] for r in rows]

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=640);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    OUT.mkdir(parents=True,exist_ok=False)
    train=load_training()
    print("reused cached features",len(train),flush=True)
    hard=json.loads(joint.checked(joint.ROOT/"target/round75/hard-negatives.json","cdb4617c9a63365f96edf356c07da362e6377dd2aa3b524dc36ba227fd75f4cf"))
    prior={r["id"]:r["hard"] for r in hard["observations"]}
    pool=[]
    for e in train:
        ps=[]
        for p in prior.get(e["row"]["id"],[]):
            try:ps.append(resolve_program(e["row"],p))
            except (ValueError,KeyError,IndexError):continue
        pool.append(ps)
    model=JointPair()
    init=joint.ROOT/"target/round77/evidence-rank/weights.pt";joint.checked(init,INIT_SHA)
    status=model.load_state_dict(torch.load(init,map_location="cpu",weights_only=True),strict=False)
    assert not status.unexpected_keys and all(k.startswith("pair_") for k in status.missing_keys)
    opt=torch.optim.AdamW(model.parameters(),lr=.00065,weight_decay=.01);rng=np.random.default_rng(SEED)
    for step in range(a.steps):
        model.train();loss=[]
        for i in rng.choice(len(train),8,replace=False):
            e=train[i];g=gold_program(e["row"],rng);ng=negatives(e["row"],g,rng)
            candidates=[ng[j] for j in rng.choice(len(ng),min(3,len(ng)),replace=False)] if ng else []
            if pool[i]:candidates.extend(pool[i][j] for j in rng.choice(len(pool[i]),min(2,len(pool[i])),replace=False))
            loss.append(model.joint_loss(e,g,candidates))
        v=torch.stack(loss).mean()
        if not torch.isfinite(v):raise ValueError("nonfinite training objective")
        opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%80==0:
            print("joint pair fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),OUT/f"checkpoint-{step+1}.pt")
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w)
    model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={n:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for n,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"verifier.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-PROGRAM-4",graph_sha256=GRAPH_SHA,tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=a.steps,train_rows=len(train),manifest_sha256=MANIFEST,cache_manifest_sha256=CACHE_SHA,initial_sha256=INIT_SHA,weights_sha256=joint.sha(w.read_bytes()),export_sha256=joint.sha(artifact.read_bytes()),source_sha256=joint.sha(Path(__file__).read_bytes()),graph_sha256=GRAPH_SHA,official_validation_read=False,official_test_read=False,limitations=["Program annotation is not a guarantee of all valid natural-language interpretations.","No inference-time gold retrieval or source pointers."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
