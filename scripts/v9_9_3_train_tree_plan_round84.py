#!/usr/bin/env python3
"""Hierarchical tree expansion and globally coupled source-span assignment.

Train on frozen human FOLIO forms and the corrected UD/QA-SRL graph cache.
No development or primary rows enter fitting. Structure is generated from
parent/child frames; span decisions share pairwise potentials and undergo
joint revision rather than conditioning only on the previous emitted slot.
The span supervision remains weak surface alignment, not semantic proof.
"""
import argparse, collections, json, random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_logic_verifier_round82 import LOGIC,LOGIC_SHA,FEATURE_SHA,MANIFEST,ROOT,checked,sha,variants
from v9_9_3_train_span_logic_round76 import VOCAB,IDS

OUT=ROOT/"target/round84"
SEED=116
D=64
R=16
MAX_DEPTH=12
GRAPH_SHA="996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29"

def slot(t):
    if 17<=t<25:return 0,t-17
    if 25<=t<33:return 1,t-25
    return None

def legal(frame,seen,arities):
    kind,qdepth,arity,pos,depth,_=frame
    if kind==0:
        if depth>=MAX_DEPTH:return [11,12,13]
        return list(range(5,14))+([3,4] if qdepth<3 else [])
    if kind==1:return [i for i in range(17,17+min(8,seen[0]+1)) if arities[i-17] in (0,arity)]
    return list(range(14,14+qdepth))+list(range(25,25+min(8,seen[1]+1)))

def children(frame,t,parent):
    kind,qdepth,arity,pos,depth,_=frame
    if kind!=0:return []
    if t in (3,4):return [(0,qdepth+1,0,0,depth+1,parent)]
    if t==5:return [(0,qdepth,0,0,depth+1,parent)]
    if 6<=t<=10:return [(0,qdepth,0,i,depth+1,parent) for i in range(2)]
    if 11<=t<=13:return [(1,qdepth,t-10,0,depth+1,parent)]+[(2,qdepth,0,i+1,depth+1,parent) for i in range(t-10)]
    raise ValueError("invalid formula token")

class TreePlan(nn.Module):
    def __init__(self):
        super().__init__()
        self.text=nn.Linear(142,D)
        self.tq=nn.Linear(D,32);self.tk=nn.Linear(D,32);self.tv=nn.Linear(D,D)
        self.context=nn.Linear(2*D,D)
        self.span=nn.Linear(392+D,D)
        self.initial=nn.Linear(D,D)
        self.token=nn.Embedding(33,32)
        self.position=nn.Embedding(4,8)
        self.depth=nn.Embedding(17,8)
        self.kind=nn.Embedding(3,8)
        self.query=nn.Linear(2*D+24,D)
        self.node=nn.Linear(2*D,D)
        self.op=nn.Linear(D,33)
        self.child=nn.Linear(D+32,D)
        self.history=nn.Linear(2*D,D)
        self.slot_query=nn.Linear(D+32,D)
        self.left=nn.Linear(D,R);self.right=nn.Linear(D,R)
        self.gate=nn.Linear(2*D,R)
        self.align=nn.Linear(2*D,D)
        self.complete=nn.Linear(2*D,1)
    def encode(self,e):
        x=self.text(e["tok"]).tanh()
        v=(self.tq(x)@self.tk(x).T/(32**.5)).softmax(-1)@self.tv(x)
        x=self.context(torch.cat((x,v),-1)).tanh()
        spans=self.span(torch.cat((e["span"],torch.stack([x[a:b].mean(0) for a,b in e["pool"]])),-1)).tanh()
        return x,spans,self.initial(x.mean(0)).tanh()
    def step(self,enc,frame,history):
        x,_,_=enc;kind,qdepth,arity,pos,depth,parent=frame
        q=self.query(torch.cat((parent,history,self.position.weight[pos],self.depth.weight[min(depth,16)],self.kind.weight[kind]))).tanh()
        ctx=(x*(x@q/8).softmax(0)[:,None]).sum(0)
        h=self.node(torch.cat((q,ctx))).tanh()
        return self.op(h),h
    def expand(self,frame,t,h,history):
        p=self.child(torch.cat((h,self.token.weight[t]))).tanh()
        return children(frame,t,p),self.history(torch.cat((history,p))).tanh()
    def teacher(self,enc,program):
        stack=[(0,0,0,0,0,enc[2])];history=enc[2];seen=[0,0];arities=[0]*8
        score=[];slots=collections.defaultdict(list);nodes=[]
        for label in program:
            t=IDS[label]
            if not stack:return None
            frame=stack.pop();allowed=legal(frame,seen,arities)
            if t not in allowed:return None
            z,h=self.step(enc,frame,history)
            score.append(z[allowed].log_softmax(0)[allowed.index(t)]);nodes.append(h)
            key=slot(t)
            if key is not None:
                k,i=key;seen[k]=max(seen[k],i+1)
                if k==0:arities[i]=frame[2]
                slots[t].append(h)
            nxt,history=self.expand(frame,t,h,history)
            stack.extend(reversed(nxt))
        if stack or not slots:return None
        return torch.stack(score).mean(),slots,torch.stack(nodes).mean(0)
    def binding(self,enc,slots):
        _,s,_=enc
        ids=sorted(slots)
        q=torch.stack([self.slot_query(torch.cat((torch.stack(slots[t]).mean(0),self.token.weight[t]))).tanh() for t in ids])
        u=q@s.T/8
        l,r=self.left(s),self.right(s)
        a=q[:,None].expand(-1,len(q),-1);b=q[None].expand(len(q),-1,-1)
        gate=self.gate(torch.cat((a,b),-1)).tanh()
        # Symmetric pair potential: both ordered role interactions contribute.
        gate=gate*(1-torch.eye(len(q),device=q.device)[:,:,None])
        prob=u.softmax(-1)
        for _ in range(2):
            er=prob@r;el=prob@l
            m=(torch.einsum("ijr,jr,kr->ik",gate,er,l)+torch.einsum("jir,jr,kr->ik",gate,el,r))/(2*(R**.5)*max(1,len(q)-1))
            prob=(u+m).softmax(-1)
        return ids,q,u,l,r,gate,prob
    def complete_score(self,enc,tree,binding,assign):
        lp,_,root=tree;ids,q,u,l,r,gate,prob=binding
        if len(assign)!=len(ids):raise ValueError("incomplete assignment")
        n=len(ids);ix=torch.tensor(assign,dtype=torch.long,device=u.device)
        unary=u[torch.arange(n),ix].mean()
        pair=torch.einsum("ir,ijr,jr->",l[ix],gate,r[ix])/(2*(R**.5)*max(1,n*(n-1)))
        s=enc[1][ix]
        alignment=self.align(torch.cat((q,s),-1)).tanh().mean(0)
        final=self.complete(torch.cat((root,alignment))).squeeze()
        return lp+unary+pair+final
    def loss(self,e,rng,negatives):
        enc=self.encode(e);tree=self.teacher(enc,e["program"])
        if tree is None:return None
        lp,slots,root=tree;b=self.binding(enc,slots);ids,*_,prob=b
        loss=-lp
        target=[e["targets"].get(VOCAB[t],[]) for t in ids]
        anchors=[-prob[i,ix].sum().clamp_min(1e-12).log()*(1. if e["anchor_kind"][VOCAB[ids[i]]]=="surface" else .35) for i,ix in enumerate(target) if ix]
        if anchors:loss=loss+torch.stack(anchors).mean()
        # Contrast complete structure and binding, only for rows with every
        # slot anchored; avoid teaching guessed identities as annotations.
        if all(target):
            assign=[int(rng.choice(ix)) for ix in target]
            if any(assign[i]==assign[j] and slot(ids[i])[0]==slot(ids[j])[0] for i in range(len(ids)) for j in range(i)):return loss
            good=self.complete_score(enc,tree,b,assign);bad=[]
            # Actual alternative formula with a finite non-equivalence witness.
            for item in negatives[:2]:
                t=self.teacher(enc,item["program"])
                if t is None:continue
                bb=self.binding(enc,t[1])
                if bb[0]==ids:bad.append(self.complete_score(enc,t,bb,assign))
            # Plausible high-scoring wrong span, not a random character.
            for i in rng.choice(len(ids),min(2,len(ids)),replace=False):
                if e["anchor_kind"][VOCAB[ids[i]]]!="surface":continue
                forbidden=set(target[i])|{assign[j] for j in range(len(ids)) if i!=j and slot(ids[i])[0]==slot(ids[j])[0]}
                # Exclude alternate overlapping spellings of the same mention.
                a,bound=e["pool"][assign[i]]
                candidates=[j for j in prob[i].detach().argsort(descending=True).tolist() if j not in forbidden and (e["pool"][j][1]<=a or e["pool"][j][0]>=bound)]
                if candidates:
                    wrong=assign.copy();wrong[i]=candidates[0]
                    bad.append(self.complete_score(enc,tree,b,wrong))
            if bad:loss=loss-torch.stack([good]+bad).log_softmax(0)[0]
        return loss

@torch.no_grad()
def predict(model,e):
    enc=model.encode(e)
    # Structure beam with true parent states; source assignments are handled
    # jointly after complete formula generation, not during prefix pruning.
    initial=(0.,[],[(0,0,0,0,0,enc[2])],enc[2],[0,0],[0]*8)
    active=[initial];done=[]
    for _ in range(64):
        nxt=[]
        for lp,p,stack,hist,seen,arity in active:
            frame=stack[-1];z,h=model.step(enc,frame,hist);allowed=legal(frame,seen,arity)
            if not allowed:continue
            scores=z[allowed].log_softmax(0)
            for j in sorted(range(len(allowed)),key=lambda j:(-float(scores[j]),j))[:4]:
                t=allowed[j];new=p+[VOCAB[t]];score=lp+float(scores[j])
                se=seen.copy();ar=arity.copy();k=slot(t)
                if k is not None:
                    a,b=k;se[a]=max(se[a],b+1)
                    if a==0:ar[b]=frame[2]
                child,history=model.expand(frame,t,h,hist)
                st=stack[:-1]+list(reversed(child))
                if not st:done.append((score/len(new),new))
                else:nxt.append((score,new,st,history,se,ar))
        nxt.sort(key=lambda x:-x[0]);active=nxt[:12]
        if not active:break
    done.sort(key=lambda x:(-x[0],x[1]));results=[]
    for _,p in done[:12]:
        tree=model.teacher(enc,p)
        if tree is None:continue
        binding=model.binding(enc,tree[1]);ids,q,u,l,r,g,prob=binding
        # Global candidate assignment, using learned pairwise interaction.
        n=len(ids)
        potential=torch.einsum("kr,ijr,lr->ijkl",l,g,r)/(2*(R**.5)*max(1,n-1)) if len(e["pool"])<=128 else None
        def pair(i,j,a,b):
            if potential is not None:return float(potential[i,j,a,b]+potential[j,i,b,a])
            return float((l[a]*g[i,j]*r[b]+l[b]*g[j,i]*r[a]).sum())/(2*(R**.5)*max(1,n-1))
        beam=[(0.,[])]
        for i in range(n):
            new=[]
            for score,assign in beam:
                for a in prob[i].argsort(descending=True).tolist()[:12]:
                    if any(a==v and slot(ids[i])[0]==slot(ids[j])[0] for j,v in enumerate(assign)):continue
                    new.append((score+float(u[i,a])+sum(pair(i,j,a,b) for j,b in enumerate(assign)),assign+[a]))
            beam=sorted(new,key=lambda x:-x[0])[:8]
        for _,a in beam[:4]:
            # Coordinate revision against ALL other current bindings.
            a=a.copy()
            for _ in range(2):
                for i in range(n):
                    options=[j for j in prob[i].argsort(descending=True).tolist()[:12] if all(j!=v or k==i or slot(ids[i])[0]!=slot(ids[k])[0] for k,v in enumerate(a))]
                    if not options:continue
                    a[i]=max(options,key=lambda v:(float(u[i,v])+sum(pair(i,j,v,b) for j,b in enumerate(a) if i!=j),-v))
            score=float(model.complete_score(enc,tree,binding,a))
            bindings={VOCAB[t]:e["pool"][v] for t,v in zip(ids,a)}
            results.append(dict(program=p,bindings=bindings,score=score,executable=[("p%d-%d"%tuple(bindings[t])) if t in bindings else t for t in p]))
    results.sort(key=lambda x:-x["score"]);seen=set();out=[]
    for p in results:
        key=tuple(p["executable"])
        if key in seen:continue
        seen.add(key);out.append(p)
        if len(out)==6:break
    return out

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=640);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    checked(LOGIC/"logic.json",LOGIC_SHA);checked(LOGIC/"train-features.pt",FEATURE_SHA)
    rows=torch.load(LOGIC/"train-features.pt",map_location="cpu",weights_only=True)
    OUT.mkdir(parents=True,exist_ok=False)
    contrasts={r["id"]:r["structural_negatives"] for r in json.loads((ROOT/"target/round82/training-contrast.json").read_bytes())}
    model=TreePlan();opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    used=0
    for step in range(a.steps):
        losses=[];model.train()
        for i in rng.choice(len(rows),8,replace=False):
            e=rows[i];ng=contrasts.get(e["row"]["id"],[])
            chosen=[ng[j] for j in rng.choice(len(ng),min(2,len(ng)),replace=False)] if ng else []
            v=model.loss(e,rng,chosen)
            if v is not None:losses.append(v);used+=1
        if not losses:continue
        v=torch.stack(losses).mean()
        if not torch.isfinite(v):raise ValueError("nonfinite training")
        opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%80==0:
            print("tree plan fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),OUT/f"checkpoint-{step+1}.pt")
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={k:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for k,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"planner.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-TREE-PLAN-1",logic_sha256=LOGIC_SHA,graph_sha256=GRAPH_SHA,tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=a.steps,train_rows=len(rows),train_draws=used,folio_manifest_sha256=MANIFEST,train_features_sha256=FEATURE_SHA,logic_sha256=LOGIC_SHA,graph_sha256=GRAPH_SHA,contrast_sha256=sha((ROOT/"target/round82/training-contrast.json").read_bytes()),weights_sha256=sha(w.read_bytes()),export_sha256=sha(artifact.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),official_validation_read=False,limitations=["Weak span labels; no independent natural-language equivalence certification.","No primary or development rows in fitting."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as f:json.dump(report,f,sort_keys=True)
    print(report,flush=True)

if __name__=="__main__":main()
