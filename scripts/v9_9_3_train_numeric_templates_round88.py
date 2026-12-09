#!/usr/bin/env python3
"""Complete numeric program structure induction and coupled binding.

All structures are induced from the human annotated, company-disjoint FinQA
training partition. No validation, primary or holdout label is opened by fit.
The learned template inventory bounds expressivity: unseen structures must
remain unsupported, not be claimed as exact semantic proof.
"""
import argparse,collections,json,math,random,re
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_joint_pair_round80 import load_training,MANIFEST,CACHE_SHA,GRAPH_SHA
from v9_9_3_train_program_tree_round67 import gold_program,negatives,exact_result
from v9_9_3_train_joint_tree_round74 import OPS,CONSTANTS
from v9_9_3_train_joint_numeric_program_round66 import ROOT,sha

OUT=ROOT/"target/round88"
SEED=119
D=64
LEX=256
R=16
# Local lexical residual. Hash over UTF-8 bytes is explicitly shared with Rust.
# No document IDs, company labels, gold retrieval masks, or answer values.
WORD=re.compile(rb"[a-z]+|[0-9]+")
def hash_token(x):
    h=2166136261
    for c in x:h=((h^c)*16777619)&0xffffffff
    return h
def lexical(raw,limit,tail=False):
    words=WORD.findall(raw.lower())
    words=words[-limit:] if tail else words[:limit]
    out=np.zeros(LEX,dtype=np.float32)
    tokens=[b"#" if w[0] in b"0123456789" else w for w in words]
    def add(x):
        h=hash_token(x);out[h%LEX]+=1 if h&0x80000000 else -1
    for w in tokens:
        add(b"u:"+w)
        z=b"^"+w+b"$"
        for i in range(len(z)-2):add(b"g:"+z[i:i+3])
    for a,b in zip(tokens,tokens[1:]):add(b"b:"+a+b":"+b)
    norm=float(np.linalg.norm(out))
    return torch.from_numpy(out/max(1.,norm))

def augment(e):
    r=e["row"];e["ql"]=lexical(r["question"].encode(),64)
    cache=[x["text"].encode() for x in r["records"]]
    e["nl"]=torch.stack([torch.cat((lexical(cache[n["record"]][:n["start"]],24,True),lexical(cache[n["record"]][n["end"]:],24))) for n in r["numbers"]])
    return e

# Templates preserve ordered operands, aliasing of annotated source mentions,
# constants and references to preceding steps. A slot is not a numeric value.
def template(row):
    slots={};shape=[]
    for step in row["program"]:
        args=[]
        for a in step["args"]:
            k=a["kind"]
            if k=="number":
                key=tuple(a["pointers"]);i=slots.setdefault(key,len(slots));args.append((0,i))
            elif k=="constant":args.append((1,CONSTANTS.index(a["value"])))
            else:args.append((2,a["index"]))
        shape.append((OPS.index(step["op"]),*args))
    return tuple(shape),list(slots)

def bound_program(p):
    slots={};shape=[]
    for op,args in p:
        a=[]
        for k,v in args:
            if k=="pointer":a.append((0,slots.setdefault(v,len(slots))))
            elif k=="constant":a.append((1,CONSTANTS.index(v)))
            else:a.append((2,v))
        shape.append((OPS.index(op),*a))
    return tuple(shape),list(slots)

def live(shape):
    used=set();stack=[len(shape)-1]
    while stack:
        i=stack.pop()
        if i in used:continue
        if i<0 or i>=len(shape):return False
        used.add(i)
        for k,v in shape[i][1:]:
            if k==2:
                if v>=i:return False
                stack.append(v)
    return len(used)==len(shape) and all(x[0]!=4 for x in shape[:-1])

class TemplatePlan(nn.Module):
    def __init__(self,count):
        super().__init__()
        self.query=nn.Linear(128+LEX,D)
        self.mention=nn.Linear(518+LEX*2+D,D)
        self.att=nn.Linear(D,1)
        self.context=nn.Linear(D*2,D)
        self.templates=nn.Embedding(count,D)
        self.template_rank=nn.Linear(D,count)
        self.slots=nn.Embedding(12,16)
        self.slot_query=nn.Linear(D*2+16,D)
        self.left=nn.Linear(D,R);self.right=nn.Linear(D,R)
        self.gate=nn.Linear(D*2,R)
        self.ops=nn.Embedding(5,16);self.constants=nn.Embedding(16,D)
        self.compose=nn.Linear(4*D+16,D)
        self.final=nn.Linear(3*D,1)
    def encode(self,e):
        q=self.query(torch.cat((e["q"],e["ql"]))).tanh()
        h=self.mention(torch.cat((e["n"],e["nl"],q.expand(len(e["n"]),-1)),-1)).tanh()
        ctx=self.context(torch.cat((q,(h*self.att(h).softmax(0)).sum(0)))).tanh()
        return ctx,h,self.template_rank(ctx).log_softmax(0)
    def binding(self,enc,t,n):
        ctx,h,_=enc
        te=self.templates.weight[t]
        q=self.slot_query(torch.cat((ctx.expand(n,-1),te.expand(n,-1),self.slots.weight[:n]),-1)).tanh()
        u=q@h.T/8;l=self.left(h);r=self.right(h)
        a=q[:,None].expand(-1,n,-1);b=q[None].expand(n,-1,-1)
        g=self.gate(torch.cat((a,b),-1)).tanh()*(1-torch.eye(n,device=q.device)[:,:,None])
        prob=u.softmax(-1)
        for _ in range(2):
            er=prob@r;el=prob@l
            m=(torch.einsum("ijr,jr,kr->ik",g,er,l)+torch.einsum("jir,jr,kr->ik",g,el,r))/(2*(R**.5)*max(1,n-1))
            prob=(u+m).softmax(-1)
        return q,u,l,r,g,prob
    def score(self,enc,t,shape,b,assignment):
        ctx,h,rank=enc;q,u,l,r,g,prob=b
        n=len(assignment);ix=torch.tensor(assignment,dtype=torch.long,device=h.device)
        unary=u[torch.arange(n),ix].mean()
        pair=torch.einsum("ir,ijr,jr->",l[ix],g,r[ix])/(2*(R**.5)*max(1,n*(n-1)))
        nodes=[]
        for op,a,b in shape:
            def get(arg):
                k,v=arg
                return h[assignment[v]] if k==0 else self.constants.weight[v] if k==1 else nodes[v]
            a,b=get(a),get(b)
            x,y=(a+b,(a-b).abs()) if op in (0,2) else (a,b)
            nodes.append(self.compose(torch.cat((ctx,x,y,a*b,self.ops.weight[op]))).tanh())
        return rank[t]+unary+pair+self.final(torch.cat((ctx,nodes[-1],torch.stack(nodes).mean(0)))).squeeze()
    def loss(self,e,shape,target,t,lookup,rng):
        enc=self.encode(e);b=self.binding(enc,t,len(target))
        p=b[-1]
        loss=-enc[2][t]+torch.stack([-p[i,ids].sum().clamp_min(1e-12).log() for i,ids in enumerate(target)]).mean()
        assign=[int(rng.choice(ids)) for ids in target]
        g=tuple((OPS[o],tuple(("pointer",assign[v]) if k==0 else ("constant",CONSTANTS[v]) if k==1 else ("step",v) for k,v in (a,b))) for o,a,b in shape)
        if len(set(assign))!=len(assign):return loss
        good=self.score(enc,t,shape,b,assign);bad=[]
        ng=negatives(e["row"],g,rng)
        # Contrast mathematically executable wrong interpretations, including
        # operation changes, argument reversal and earlier-result substitution.
        for j in rng.permutation(len(ng))[:12]:
            s,a=bound_program(ng[j]);other=lookup.get(s)
            if other is None or not a or not live(s):continue
            bb=self.binding(enc,other,len(a))
            bad.append(self.score(enc,other,s,bb,a))
            if len(bad)==4:break
        # Plausible high-scoring alternative source assignment.
        for i in rng.choice(len(assign),min(2,len(assign)),replace=False):
            alternatives=[j for j in p[i].detach().argsort(descending=True).tolist() if j not in target[i] and j not in assign]
            for j in alternatives[:4]:
                a=assign.copy();a[i]=j
                gp=tuple((OPS[o],tuple(("pointer",a[v]) if k==0 else ("constant",CONSTANTS[v]) if k==1 else ("step",v) for k,v in (x,y))) for o,x,y in shape)
                result=exact_result(e["row"],gp)
                if result is not None and result!=exact_result(e["row"],g):
                    bad.append(self.score(enc,t,shape,b,a));break
        if bad:loss=loss-torch.stack([good]+bad).log_softmax(0)[0]
        return loss

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=800);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    OUT.mkdir(exist_ok=False)
    train=load_training()
    rows=[];counts=collections.Counter()
    for e in train:
        shape,target=template(e["row"])
        if not 1<=len(target)<=12 or not live(shape):continue
        counts[shape]+=1;rows.append((augment(e),shape,target))
    shapes=sorted(counts,key=lambda s:(-counts[s],s));lookup={s:i for i,s in enumerate(shapes)}
    print("complete training",len(rows),"templates",len(shapes),flush=True)
    inventory=dict(schema="ALR-NATIVE-NUMERIC-TEMPLATES-1",templates=shapes,counts=[counts[s] for s in shapes],train_ids=[e["row"]["id"] for e,_,_ in rows],manifest_sha256=MANIFEST)
    with (OUT/"inventory.json").open("x",encoding="utf8") as f:json.dump(inventory,f,sort_keys=True)
    model=TemplatePlan(len(shapes));opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    for step in range(a.steps):
        model.train();loss=[]
        for i in rng.choice(len(rows),12,replace=False):
            e,s,t=rows[i];loss.append(model.loss(e,s,t,lookup[s],lookup,rng))
        v=torch.stack(loss).mean()
        if not torch.isfinite(v):raise ValueError("nonfinite complete-program objective")
        opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%100==0:
            print("complete program fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),OUT/f"checkpoint-{step+1}.pt")
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={k:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for k,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"planner.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-NUMERIC-TEMPLATE-1",graph_sha256=GRAPH_SHA,templates=shapes,tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=a.steps,train_rows=len(rows),templates=len(shapes),manifest_sha256=MANIFEST,cache_manifest_sha256=CACHE_SHA,inventory_sha256=sha((OUT/"inventory.json").read_bytes()),graph_sha256=GRAPH_SHA,weights_sha256=sha(w.read_bytes()),export_sha256=sha(artifact.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),official_validation_read=False,official_test_read=False,limitations=["Finite learned structure inventory cannot generate unseen templates.","Weak annotated alternative operand spans; exact arithmetic does not certify semantic intent.","Lexical residual is supplementary, not a semantic authority."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
