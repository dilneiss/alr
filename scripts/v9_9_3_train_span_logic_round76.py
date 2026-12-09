#!/usr/bin/env python3
"""Corrected QA-SRL graph -> joint FOLIO structure and whole-span compiler.

The shared contextual graph is frozen. Human FOLIO ASTs supervise logical
structure and within-story identity; surface matches provide explicitly weak
span labels. Predicted QA-SRL roles enter both tokens and candidate spans.
No heldout story or primary benchmark answer is used in training.
"""
import argparse,collections,json,math,random,unicodedata
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_export_native_graph_round73 import load as load_graph,MODEL_SHA,MAP_SHA,SPLIT_SHA
from v9_9_3_train_proposition_compiler_round59 import ROOT,DIR,MANIFEST,checked,sha,load,words,abstract,FIXED,IDS,allowed,advance
from v9_9_3_train_span_graph_round63 import spans,NROLE,batch,grams,MAX_GRAMS
OUT=ROOT/"target/round76"
SEED=111
VOCAB=FIXED
N=len(VOCAB)
D=96
def canon(s):
    return "".join(c for c in unicodedata.normalize("NFKD",s.casefold()) if c.isalnum())
def candidate_spans(ts,edges):
    def boundary(w):return bool(w) and all(c.isalnum() or c=="_" for c in w)
    pool={(a,b) for a in range(len(ts)) for b in range(a+1,min(len(ts),a+8)+1) if boundary(ts[a]) and boundary(ts[b-1])}
    pool.update((a,b) for _,a,b,_ in edges if boundary(ts[a]) and boundary(ts[b-1]))
    return sorted(pool)
@torch.no_grad()
def capture(rows,graph,vocab,labels):
    ex=[];eligible=[]
    for r in rows:
        ts=[w[0] for w in words(r["text"])]
        if not 1<=len(ts)<=64:continue
        if labels:
            try:program,slots=abstract(r["ast"])
            except (ValueError,KeyError):continue
        else:program,slots=None,None
        eligible.append(dict(row=r,forms=ts,w=[2]+[vocab.get(t.casefold(),1) for t in ts],c=[[0]*MAX_GRAMS]+[grams(t) for t in ts],edges=[],program=program,slots=slots))
    for i in range(0,len(eligible),16):
        rs=eligible[i:i+16];w,c,m,_=batch(rs);h=graph.encode(w,c,m)
        for j,r in enumerate(rs):
            ts=r["forms"];n=len(ts);v=h[j,:n];ps=torch.where(graph.pred(v).squeeze(-1)>0)[0];edges=[]
            if len(ps):
                st=spans(n);z=graph.score(v,ps,st);counts=graph.count(v[ps]).argmax(-1)
                for k,p in enumerate(ps.tolist()):
                    valid=~((st[:,0]<=p)&(p<st[:,1]));count=min(int(counts[k]),int(valid.sum())*NROLE)
                    for ix in z[k].masked_fill(~valid[:,None],-1e4).flatten().topk(count).indices.tolist():
                        a,b=st[ix//NROLE].tolist();edges.append((p,a,b,ix%NROLE))
            pool=candidate_spans(ts,edges)
            if not pool:continue
            roles=torch.zeros(n,14);span_roles=collections.defaultdict(set)
            for p,a,b,role in edges:
                roles[p,role]=1;roles[a:b,7+role]=1;span_roles[(a,b)].add(role)
            tok=torch.cat((v,roles),-1);sf=[]
            for a,b in pool:
                rv=torch.tensor([float(k in span_roles[(a,b)]) for k in range(7)]+[(b-a)/24.])
                sf.append(torch.cat((v[a],v[b-1],v[a:b].mean(0),rv)))
            # Weak alignment from human annotation symbol spelling, not a
            # manually labeled semantic equivalence. Preserve multiword spans.
            targets={};anchor_kind={}
            if labels:
                old={(b["kind"],b["symbol"]):b["token"] for b in r["row"]["bindings"]}
                for slot,(kind,symbol) in r["slots"].items():
                    hit=[k for k,(a,b) in enumerate(pool) if canon("".join(ts[a:b]))==canon(symbol)]
                    if hit:targets[slot]=hit;anchor_kind[slot]="surface"
                    elif (kind,symbol) in old:
                        a=old[(kind,symbol)]
                        if (a,a+1) in pool:targets[slot]=[pool.index((a,a+1))];anchor_kind[slot]="weak_prior"
            ex.append(dict(row=r["row"],forms=ts,program=r["program"],slots=r["slots"],targets=targets,anchor_kind=anchor_kind,tok=tok,span=torch.stack(sf),pool=pool,edges=edges))
        if i%256==0:print("capture logic",i,len(eligible),flush=True)
    return ex
class SpanLogic(nn.Module):
    def __init__(self):
        super().__init__()
        self.key=nn.Linear(142,D);self.value=nn.Linear(142,D);self.initial=nn.Linear(142,D)
        self.span_key=nn.Linear(392,D)
        self.token=nn.Embedding(N,48);self.query=nn.Linear(D,D);self.cell=nn.GRUCell(D+48,D)
        self.fixed=nn.Linear(2*D,N);self.anchor=nn.Linear(2*D,D)
        self.slot=nn.Linear(2*D,64)
        self.verifier=nn.Linear(2*D,1)
        self.bind=nn.Linear(2*D,D)
    def begin(self,e):
        x=e["tok"];return self.key(x),self.value(x),self.initial(x.mean(0)).tanh(),self.span_key(e["span"]).tanh()
    def step(self,prev,state,k,v,s):
        a=(k@self.query(state)/math.sqrt(D)).softmax(0);ctx=(a[:,None]*v).sum(0)
        state=self.cell(torch.cat((self.token.weight[prev],ctx))[None],state[None])[0]
        f=torch.cat((state,ctx));anchor=s@self.anchor(f)/math.sqrt(D)
        return self.fixed(f),state,self.slot(f),anchor,f
    def teacher(self,e,program,supervise,forced=None):
        k,v,state,s=self.begin(e);prev=IDS["bos"];seen={"s":set(),"k":set()};stack=[("f",0)]
        terms=[];bindings=[];vectors=[];last=None
        for t in program+["eos"]:
            logits,state,slot,pointer,last=self.step(prev,state,k,v,s)
            legal=allowed(stack,"abstract",len(e["forms"]),seen)
            if IDS[t] not in legal:return None
            terms.append(logits[legal].log_softmax(0)[legal.index(IDS[t])])
            if t in e["slots"] and t not in seen[t[0]]:
                target=([forced[1]] if forced is not None and t==forced[0] else e["targets"].get(t))
                if target:
                    logp=torch.logsumexp(pointer.log_softmax(0)[target],0)
                    span=s[target].mean(0)
                    terms.append(logp)
                    if supervise:bindings.append(-logp*(1. if e["anchor_kind"][t]=="surface" else .35))
                else:span=(pointer.softmax(0)[:,None]*s).sum(0)
                state=self.bind(torch.cat((state,span))).tanh()
                if supervise:vectors.append((e["row"]["story"],e["slots"][t],F.normalize(slot,dim=0)))
            if t=="eos":break
            advance(stack,t,seen);prev=IDS[t]
        if stack:return None
        seq=torch.stack(terms).mean()
        return seq+self.verifier(last).squeeze(),-seq,bindings,vectors
    def loss(self,e,rng):
        p=e["program"];gold=self.teacher(e,p,True)
        if gold is None:return None
        score,seq,bindings,vectors=gold;variants=[]
        for i,t in enumerate(p):
            choices={"and":("or","imp","xor"),"or":("and","imp","xor"),"imp":("and","or"),"xor":("and","or"),"all":("some",),"some":("all",)}.get(t,())
            for z in choices:variants.append(p[:i]+[z]+p[i+1:])
        if p[0]=="not":variants.append(p[1:])
        else:variants.append(["not"]+p)
        neg=[]
        for i in rng.choice(len(variants),min(3,len(variants)),replace=False):
            z=self.teacher(e,variants[i],False)
            if z is not None:neg.append(z[0])
        # Same grammatical tree, alternative local participant/predicate
        # binding; this supervises annotation agreement, not world truth.
        if e["targets"]:
            slot=list(e["targets"])[int(rng.integers(len(e["targets"])))]
            wrong=[i for i in range(len(e["pool"])) if i not in e["targets"][slot]]
            if wrong:
                z=self.teacher(e,p,False,(slot,int(rng.choice(wrong))))
                if z is not None:neg.append(z[0])
        contrast=-torch.stack([score]+neg).log_softmax(0)[0]
        return seq+contrast+(torch.stack(bindings).mean() if bindings else seq*0),vectors
    @torch.no_grad()
    def decode(self,e):
        k,v,state,s=self.begin(e);active=[(0.,state,IDS["bos"],[("f",0)],{"s":set(),"k":set()},[],{}, {},None)]
        done=[]
        for _ in range(65):
            nxt=[]
            for lp,state,prev,stack,seen,p,bindings,vecs,_ in active:
                z,state,slot,anchor,f=self.step(prev,state,k,v,s);legal=allowed(stack,"abstract",len(e["forms"]),seen)
                probs=z[legal].log_softmax(0)
                for j in sorted(range(len(legal)),key=lambda i:(-float(probs[i]),i))[:3]:
                    ix=legal[j];t=VOCAB[ix];score=lp+float(probs[j])
                    if t=="eos":
                        done.append(dict(score=score/(len(p)+1)+float(self.verifier(f)),program=p,bindings=bindings,vectors=vecs));continue
                    a=stack.copy();b={k:v.copy() for k,v in seen.items()};c=bindings.copy();d=vecs.copy()
                    if t[0] in ("s","k") and t[1:].isdigit() and t not in c:
                        # Retain alternate bindings with distinct span pointers.
                        choices=anchor.log_softmax(0)
                        occupied={tuple(c[x]) for x in c if x[0]==t[0]}
                        for n in sorted(range(len(choices)),key=lambda i:(-float(choices[i]),i))[:4]:
                            if tuple(e["pool"][n]) in occupied:continue
                            c1=c.copy();d1=d.copy();c1[t]=e["pool"][n];d1[t]=F.normalize(slot,dim=0).tolist()
                            a1=a.copy();b1={k:v.copy() for k,v in b.items()};advance(a1,t,b1)
                            bound_state=self.bind(torch.cat((state,s[n]))).tanh()
                            nxt.append((score+float(choices[n]),bound_state,ix,a1,b1,p+[t],c1,d1,f))
                    else:
                        advance(a,t,b);nxt.append((score,state,ix,a,b,p+[t],c,d,f))
            nxt.sort(key=lambda x:-x[0]);active=nxt[:6]
            if not active:break
        done.sort(key=lambda x:-x["score"])
        for o in done[:6]:
            o["executable"]=[("p%d-%d"%tuple(o["bindings"][t])) if t in o["bindings"] else t for t in o["program"]]
        return done[:6]

def main():
    p=argparse.ArgumentParser();p.add_argument("--epochs",type=int,default=5);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    OUT.mkdir(parents=True,exist_ok=False)
    m=json.loads(checked(DIR/"manifest.json",MANIFEST));mapping,graph=load_graph()
    train=capture(load("train",m),graph,mapping["vocab"],True)
    print("train",len(train),"span_labels",sum(len(e["targets"]) for e in train),"multiword",sum(any(e["pool"][i][1]-e["pool"][i][0]>1 for i in v) for e in train for v in e["targets"].values()),flush=True)
    # Cache raw contextual features and train-only labels for resumption.
    torch.save(train,OUT/"train-features.pt")
    model=SpanLogic();opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    stories=collections.defaultdict(list)
    for i,e in enumerate(train):stories[e["row"]["story"]].append(i)
    for ep in range(a.epochs):
        model.train();order=list(stories);rng.shuffle(order);losses=[]
        for start in range(0,len(order),4):
            ix=[j for story in order[start:start+4] for j in stories[story]]
            rng.shuffle(ix);ix=ix[:24];parts=[];vectors=[]
            for i in ix:
                z=model.loss(train[i],rng)
                if z is not None:parts.append(z[0]);vectors.extend(z[1])
            if not parts:continue
            loss=torch.stack(parts).mean()
            if len(vectors)>1:
                vv=torch.stack([v for _,_,v in vectors]);sim=vv@vv.T/.15
                same=torch.tensor([[a[0]==b[0] and a[1][0]==b[1][0] for b in vectors] for a in vectors])
                same&=~torch.eye(len(vectors),dtype=torch.bool)
                pos=torch.tensor([[a[:2]==b[:2] for b in vectors] for a in vectors])&same
                good=pos.any(1)&(same&~pos).any(1)
                if good.any():loss=loss+.25*(torch.logsumexp(sim.masked_fill(~same,-1e4)[good],1)-torch.logsumexp(sim.masked_fill(~pos,-1e4)[good],1)).mean()
            opt.zero_grad();loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step();losses.append(float(loss.detach()))
        print("epoch",ep+1,len(losses),sum(losses)/len(losses),flush=True)
        torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),epoch=ep+1),OUT/f"checkpoint-{ep+1}.pt")
    model.eval();weight=OUT/"weights.pt";torch.save(model.state_dict(),weight)
    tensors={k:dict(shape=list(v.shape),values=v.flatten().tolist()) for k,v in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"logic.json"
    with artifact.open("x",encoding="utf8") as f:json.dump(dict(schema="ALR-NATIVE-LOGIC-1",graph_sha256="996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29",tensors=tensors),f,sort_keys=True,separators=(",",":"),allow_nan=False)
    freeze=dict(development_only=True,promotion_eligible=False,seed=SEED,epochs=a.epochs,train_rows=len(train),source_sha256=sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,qasrl_split_sha256=SPLIT_SHA,graph_source_sha256=MODEL_SHA,graph_mapping_sha256=MAP_SHA,weights_sha256=sha(weight.read_bytes()),artifact_sha256=sha(artifact.read_bytes()),official_validation_read=False,limitations=["Symbol-to-span supervision is weak spelling alignment, not human span equivalence.","Structural mutations are annotation alternatives, not verified contradictions.","Native Rust decoder and independent qualification pending."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as f:json.dump(freeze,f,sort_keys=True)
    print("freeze",freeze,flush=True)
    # Only now open development. Raw text features; no annotation needed
    # for generation. Score shape separately from conditional Rust proofs.
    dev=load("dev",m);examples=capture(dev,graph,mapping["vocab"],False)
    pred={e["row"]["id"]:model.decode(e) for e in examples}
    with (OUT/"dev-proposals.json").open("x",encoding="utf8") as f:json.dump(pred,f,sort_keys=True,ensure_ascii=False)
    print("dev proposals",len(pred),sum(bool(v) for v in pred.values()),flush=True)
if __name__=="__main__":main()
