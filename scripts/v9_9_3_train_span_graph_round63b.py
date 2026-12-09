#!/usr/bin/env python3
"""Raw-text predicate/whole-argument graph learning, CPU deterministic.

Human QA-SRL question words are coarse role labels, not agent/patient.
Two architectures share data and initialization: factorized endpoints versus
full-span content and directed predicate/argument interaction. Train on
human positive edges and unannotated alternatives as ranking negatives;
incomplete annotation makes measured precision a lower-bound diagnostic.
"""
import argparse,collections,hashlib,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_role_relation_round54 import ArcParser,ROOT,ROLE_FREEZE,OUT,checked,grams,MAX_GRAMS,sha
DIR=ROOT/"target/round63b/qasrl"
ROLES=("who","what","when","where","why","how","other")
NROLE=len(ROLES)
MAX_SPAN=24
MAX_EDGES=16

def read(path,digest):return [json.loads(l) for l in checked(path,digest).splitlines()]
def prepare(rows,vocab):
    out=[]
    for r in rows:
        ts=r["forms"]
        if " ".join(ts)!=r["text"]:raise ValueError("token mismatch")
        out.append(dict(row=r,w=[2]+[vocab.get(t.casefold(),1) for t in ts],c=[[0]*MAX_GRAMS]+[grams(t) for t in ts],edges=[(p,a,b,ROLES.index(role)) for p,a,b,role in r["edges"]]))
    return out

def batch(rows):
    n=len(rows);m=max(len(r["w"]) for r in rows)
    w=torch.zeros(n,m,dtype=torch.long);c=torch.zeros(n,m,MAX_GRAMS,dtype=torch.long);mask=torch.zeros(n,m,dtype=torch.bool)
    pred=torch.zeros(n,m-1)
    for i,r in enumerate(rows):
        t=len(r["w"]);w[i,:t]=torch.tensor(r["w"]);c[i,:t]=torch.tensor(r["c"]);mask[i,:t]=True
        for p,*_ in r["edges"]:pred[i,p]=1
    return w,c,mask,pred

class SpanGraph(nn.Module):
    def __init__(self,parser,kind):
        super().__init__();self.parser=parser;self.kind=kind
        self.pred=nn.Linear(128,1)
        self.p=nn.Linear(128,64)
        self.start=nn.Linear(128,64);self.end=nn.Linear(128,64)
        self.span=nn.Sequential(nn.Linear(128*3+8,96),nn.GELU(),nn.Linear(96,64))
        self.length=nn.Embedding(MAX_SPAN+1,8)
        self.role=nn.Parameter(torch.empty(NROLE,64));nn.init.xavier_uniform_(self.role)
        self.rolebias=nn.Linear(128,NROLE)
        self.count=nn.Linear(128,MAX_EDGES+1)
    def encode(self,w,c,mask):
        p=self.parser
        ch=p.char(c).sum(2)/(c!=0).sum(2,keepdim=True).clamp_min(1)
        lang=p.language(torch.zeros(w.shape[0],dtype=torch.long))[:,None,:].expand(-1,w.size(1),-1)
        ws=p.word(w)
        if self.training:ws=ws.masked_fill((torch.rand(w.shape)<.1)[:,:,None],0)
        x=p.drop(torch.cat((ws,ch,lang),-1))
        packed=nn.utils.rnn.pack_padded_sequence(x,mask.sum(1).cpu(),batch_first=True,enforce_sorted=False)
        h,_=p.context(packed);h,_=nn.utils.rnn.pad_packed_sequence(h,batch_first=True,total_length=w.size(1))
        if self.kind=="whole":
            d,g=p.dep(h),p.gov(h)
            arcs=(d@p.arc)@g.transpose(1,2)+p.root_bias(g).transpose(1,2)
            arcs=arcs.masked_fill(~mask[:,None,:],-1e4)
            arcs=arcs.masked_fill(torch.eye(w.size(1),dtype=torch.bool)[None],-1e4)
            h=h+.5*(arcs.softmax(-1)@h)
        return h[:,1:]
    def score(self,h,p,spans):
        a,b=spans[:,0],spans[:,1]
        if self.kind=="whole":
            sums=F.pad(h.cumsum(0),(0,0,1,0))
            mean=(sums[b]-sums[a])/(b-a)[:,None]
            v=self.span(torch.cat((h[a],h[b-1],mean,self.length(b-a)),-1))
        else:v=self.start(h[a])+self.end(h[b-1])
        # Same span may have a different relation to another predicate.
        return torch.einsum("psc,rc->psr",torch.tanh(v[None]+self.p(h[p])[:,None]),self.role)+self.rolebias(h[p])[:,None]

def spans(n):
    return torch.tensor([(i,j) for i in range(n) for j in range(i+1,min(n,i+MAX_SPAN)+1)],dtype=torch.long)

def fit(model,rows,seed,steps):
    opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01)
    rng=np.random.default_rng(seed)
    for step in range(steps):
        model.train();chosen=[rows[i] for i in rng.choice(len(rows),16,replace=False)]
        w,c,m,pred=batch(chosen);h=model.encode(w,c,m)
        pl=F.binary_cross_entropy_with_logits(model.pred(h).squeeze(-1)[m[:,1:]],pred[m[:,1:]],pos_weight=torch.tensor(3.))
        ls=[]
        for i,r in enumerate(chosen):
            n=len(r["w"])-1;ps=sorted({e[0] for e in r["edges"]})
            st=spans(n);index={tuple(x):j for j,x in enumerate(st.tolist())}
            p=torch.tensor(ps);z=model.score(h[i,:n],p,st)
            for j,k in enumerate(ps):
                gold=[index[(a,b)]*NROLE+role for p,a,b,role in r["edges"] if p==k]
                valid=~((st[:,0]<=k)&(k<st[:,1]))
                all_logits=z[j].flatten()
                target=torch.tensor(gold)
                # Multi-positive set loss: each gold edge must beat sampled
                # unannotated alternatives, including wrong argument extent.
                neg_mask=valid[:,None].expand(-1,NROLE).reshape(-1).clone()
                neg_mask[target]=False
                neg=all_logits[neg_mask]
                if len(neg):
                    ls.append(F.softplus(torch.logsumexp(neg,0)-all_logits[target]).mean())
                count=torch.tensor([min(MAX_EDGES,len(gold))])
                ls.append(.4*F.cross_entropy(model.count(h[i,k:k+1]),count))
        loss=pl+torch.stack(ls).mean()
        opt.zero_grad();loss.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%50==0:print(model.kind,step+1,round(float(loss.detach()),4),flush=True)
    return model.eval()

@torch.no_grad()
def infer(model,rows):
    out=[]
    for i in range(0,len(rows),16):
        rs=rows[i:i+16];w,c,m,_=batch(rs);hs=model.encode(w,c,m)
        for j,r in enumerate(rs):
            n=len(r["w"])-1;h=hs[j,:n];st=spans(n)
            ps=torch.where(model.pred(h).squeeze(-1)>0)[0]
            edges=[]
            if len(ps):
                z=model.score(h,ps,st)
                counts=model.count(h[ps]).argmax(-1)
                for k,p in enumerate(ps.tolist()):
                    valid=~((st[:,0]<=p)&(p<st[:,1]))
                    scores=z[k].masked_fill(~valid[:,None],-1e4).flatten()
                    count=min(int(counts[k]),int(valid.sum())*NROLE)
                    for ix in scores.topk(count).indices.tolist():
                        a,b=st[ix//NROLE].tolist();edges.append((p,a,b,ix%NROLE))
            out.append(dict(id=r["row"]["id"],gold=r["edges"],predicted=sorted(set(edges)),predicates=ps.tolist()))
    return out

def metric(rows,obs,held):
    result={}
    for mode in ("all","heldout"):
        counts=collections.Counter()
        for r,o in zip(rows,obs,strict=True):
            assert r["row"]["id"]==o["id"]
            eligible=lambda e:mode=="all" or r["row"]["forms"][e[0]].casefold() in held
            gold={tuple(e) for e in o["gold"] if eligible(e)};pred={tuple(e) for e in o["predicted"] if eligible(e)}
            counts["gold"]+=len(gold);counts["predicted"]+=len(pred);counts["correct"]+=len(gold&pred)
            g={e[:3] for e in gold};p={e[:3] for e in pred}
            counts["span_gold"]+=len(g);counts["span_predicted"]+=len(p);counts["span_correct"]+=len(g&p)
            counts["exact_nonempty_graph"]+=bool(gold) and gold==pred
        result[mode]=dict(counts,f1=2*counts["correct"]/max(1,counts["gold"]+counts["predicted"]),span_f1=2*counts["span_correct"]/max(1,counts["span_gold"]+counts["span_predicted"]))
    return result

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--kind",choices=("boundary","whole"),required=True);ap.add_argument("--steps",type=int,default=300);ap.add_argument("--manifest",required=True);args=ap.parse_args()
    seed=101;torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(seed);random.seed(seed)
    manifest=json.loads(checked(DIR/"manifest.json",args.manifest))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    init=role/f"seed-{frozen['selected']}.pt";checked(init,frozen["weights"][frozen["selected"]])
    train,dev=[prepare(read(DIR/(p+".jsonl"),manifest["partitions"][p]["sha256"]),mapping["vocab"]) for p in ("train","dev")]
    held=set(manifest["heldout_surface_forms"]);assert all(r["row"]["forms"][e[0]].casefold() not in held for r in train for e in r["edges"])
    parser=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]));parser.load_state_dict(torch.load(init,map_location="cpu",weights_only=True))
    model=fit(SpanGraph(parser,args.kind),train,seed,args.steps)
    out=ROOT/"target/round63b"/args.kind;out.mkdir(parents=True,exist_ok=False)
    w=out/"weights.pt";torch.save(model.state_dict(),w)
    model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));assert all(torch.isfinite(t).all().item() for t in model.state_dict().values())
    obs=infer(model,dev);metrics=metric(dev,obs,held)
    report=dict(development_only=True,official_validation_read=False,official_test_read=False,promotion_eligible=False,kind=args.kind,seed=seed,steps=args.steps,device="cpu",torch_version=torch.__version__,manifest_sha256=args.manifest,source_sha256=sha(Path(__file__).read_bytes()),init_sha256=frozen["weights"][frozen["selected"]],mapping_sha256=frozen["mapping_sha256"],weights_sha256=sha(w.read_bytes()),metrics=metrics,observations=obs,limitations=["Human QA-SRL question types are coarse labels, not semantic roles of entailment.","Gold whitespace token convention used; no gold predicate positions or question input at inference.","Heldout surface forms are not disjoint lemmas; earlier UD pretraining may include them.","Unannotated alternatives are not verified semantic negatives."])
    p=out/"results.json"
    with p.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print(args.kind,metrics,sha(p.read_bytes()),flush=True)
if __name__=="__main__":main()
