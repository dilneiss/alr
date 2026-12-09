#!/usr/bin/env python3
"""Occurrence-aware attribution for complete semantic trees.

A repeated predicate/participant is one proposed semantic identity, but
EVERY occurrence gets its own original evidence span. Training labels are
projected from the independently annotated complete source sentence, not
from the other sentence that happens to mention the same symbol.
Only training stories are composed; no decision/entailment gold is used.
"""
import argparse,collections,itertools,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from v9_9_3_train_tree_plan_round84 import TreePlan,ROOT,LOGIC,FEATURE_SHA,LOGIC_SHA,GRAPH_SHA,MANIFEST,VOCAB,IDS,slot,checked,sha
from v9_9_3_train_document_tree_round85 import combine,OUT as R85
from v9_9_3_train_logic_verifier_round82 import variants
OUT=ROOT/"target/round86"
SEED=118
D=64
R=16

def occurrence_ids(program):
    result=[];atom=-1
    for i,t in enumerate(program):
        if t in ("a1","a2","a3"):atom=i
        k=slot(IDS[t])
        if k is not None:result.append((i,IDS[t],atom))
    return result

def targets_single(e):
    return {i:e["targets"][VOCAB[t]] for i,t,_ in occurrence_ids(e["program"]) if VOCAB[t] in e["targets"]}

def compose(es):
    e=combine(es)
    if not e:return None
    reverse={tuple(v):k for k,v in e["slots"].items()}
    offsets=[];start=0
    for source in es:
        offsets.append(start);start+=len(source["pool"])
    def merge(a,b):
        if b-a==1:
            x=es[a];prog=[reverse[tuple(x["slots"][t])] if t in x["slots"] else t for t in x["program"]]
            targets={i:[offsets[a]+k for k in v] for i,v in targets_single(x).items()}
            return prog,targets
        mid=(a+b)//2;l,lt=merge(a,mid);r,rt=merge(mid,b)
        return ["and"]+l+r,{**{i+1:v for i,v in lt.items()},**{i+1+len(l):v for i,v in rt.items()}}
    p,targets=merge(0,len(es))
    if p!=e["program"]:return None
    e["occurrence_targets"]=targets
    return e

class OccurrencePlan(TreePlan):
    def __init__(self):
        super().__init__()
        self.occ_query=nn.Linear(2*D+32,D)
        self.occ_span=nn.Linear(D,D)
        self.occ_left=nn.Linear(D,R);self.occ_right=nn.Linear(D,R)
        self.occ_gate=nn.Linear(2*D+4,R)
        self.occ_align=nn.Linear(2*D,D)
        self.occ_final=nn.Linear(2*D,1)
    def occurrence(self,enc,tree,program):
        ids=occurrence_ids(program)
        _,slots,_=tree
        counters=collections.Counter();qs=[]
        for _,t,_ in ids:
            h=slots[t][counters[t]];counters[t]+=1
            qs.append(self.occ_query(torch.cat((h,torch.stack(slots[t]).mean(0),self.token.weight[t]))).tanh())
        q=torch.stack(qs);s=self.occ_span(enc[1]).tanh()
        u=q@s.T/8;l,r=self.occ_left(s),self.occ_right(s)
        a=q[:,None].expand(-1,len(q),-1);b=q[None].expand(len(q),-1,-1)
        rel=torch.tensor([[[float(t==v),float(atom==other),float(i<j),float(slot(t)[0]==slot(v)[0])] for j,v,other in ids] for i,t,atom in ids],dtype=q.dtype,device=q.device)
        gate=self.occ_gate(torch.cat((a,b,rel),-1)).tanh()
        gate=gate*(1-torch.eye(len(q),device=q.device)[:,:,None])
        prob=u.softmax(-1)
        for _ in range(2):
            er=prob@r;el=prob@l
            m=(torch.einsum("ijr,jr,kr->ik",gate,er,l)+torch.einsum("jir,jr,kr->ik",gate,el,r))/(2*(R**.5)*max(1,len(q)-1))
            prob=(u+m).softmax(-1)
        return ids,q,s,u,l,r,gate,prob
    def score_occ(self,tree,b,assign):
        lp,_,root=tree;ids,q,s,u,l,r,gate,prob=b;n=len(ids)
        ix=torch.tensor(assign,dtype=torch.long,device=u.device)
        unary=u[torch.arange(n),ix].mean()
        pair=torch.einsum("ir,ijr,jr->",l[ix],gate,r[ix])/(2*(R**.5)*max(1,n*(n-1)))
        aligned=self.occ_align(torch.cat((q,s[ix]),-1)).tanh().mean(0)
        return lp+unary+pair+self.occ_final(torch.cat((root,aligned))).squeeze()
    def occ_loss(self,e,rng,ng):
        with torch.no_grad():
            enc=self.encode(e);tree=self.teacher(enc,e["program"])
        if tree is None:return None
        b=self.occurrence(enc,tree,e["program"]);ids,*_,prob=b
        if not 1<=len(ids)<=32:return None
        targets=e["occurrence_targets"]
        target=[targets.get(i,[]) for i,_,_ in ids]
        anchors=[-prob[i,x].sum().clamp_min(1e-12).log() for i,x in enumerate(target) if x]
        if not anchors:return None
        loss=torch.stack(anchors).mean()
        if not all(target):return loss
        assignment=[int(rng.choice(x)) for x in target]
        # Same identity may use different spans; different identities of the
        # same kind cannot consume the identical original source token span.
        if any(assignment[i]==assignment[j] and t!=v and slot(t)[0]==slot(v)[0] for i,(_,t,_) in enumerate(ids) for j,(_,v,_) in enumerate(ids[:i])):return loss
        good=self.score_occ(tree,b,assignment);bad=[]
        per_slot=collections.defaultdict(list)
        for (_,t,_),a in zip(ids,assignment):per_slot[t].append(a)
        for n in ng[:2]:
            p=n["program"]
            with torch.no_grad():other=self.teacher(enc,p)
            if other is None:continue
            z=self.occurrence(enc,other,p);count=collections.Counter();a=[]
            for _,t,_ in z[0]:
                if count[t]>=len(per_slot[t]):break
                a.append(per_slot[t][count[t]]);count[t]+=1
            if len(a)==len(z[0]) and count==collections.Counter(t for _,t,_ in ids):bad.append(self.score_occ(other,z,a))
        for i in rng.choice(len(ids),min(2,len(ids)),replace=False):
            pos,t,_=ids[i];allowed=set(target[i]);a,bound=e["pool"][assignment[i]]
            # A mention belonging to another clause can be an identity match
            # but is not an attribution for this occurrence. Penalize the
            # wrong attribution, not the truth of its proposition.
            wrong=[j for j in prob[i].detach().argsort(descending=True).tolist() if j not in allowed and (e["pool"][j][1]<=a or e["pool"][j][0]>=bound)]
            if wrong:
                altered=assignment.copy();altered[i]=wrong[0]
                bad.append(self.score_occ(tree,b,altered))
        if bad:loss=loss-torch.stack([good]+bad).log_softmax(0)[0]
        return loss

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=480);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    checked(LOGIC/"train-features.pt",FEATURE_SHA)
    f=json.loads((R85/"freeze.json").read_bytes());checked(R85/"weights.pt",f["weights_sha256"]);assert f["train_only"]
    rows=torch.load(LOGIC/"train-features.pt",map_location="cpu",weights_only=True)
    for e in rows:e["occurrence_targets"]=targets_single(e)
    groups=collections.defaultdict(list)
    for e in rows:groups[e["row"]["story"]].append(e)
    docs=[]
    # Fixed hash-ranked within-story compositions. No selection on labels or
    # development performance; conjunction semantics comes from human forms.
    for story,items in sorted(groups.items()):
        pairs=sorted(itertools.combinations(items,2),key=lambda es:sha((":".join(e["row"]["id"] for e in es)).encode()))[:8]
        for es in pairs:
            d=compose(es)
            if d:docs.append(d)
    OUT.mkdir(parents=True,exist_ok=False)
    print("occurrence docs",len(docs),"stories",len({e["row"]["story"] for e in docs}),"occurrences",sum(len(occurrence_ids(e["program"])) for e in docs),"anchors",sum(len(e["occurrence_targets"]) for e in docs),flush=True)
    records=[dict(id=e["row"]["id"],story=e["row"]["story"],sources=e["row"]["source_ids"],program=e["program"],targets=e["occurrence_targets"],pool=e["pool"]) for e in docs]
    with (OUT/"document-manifest.json").open("x",encoding="utf8") as h:json.dump(records,h,sort_keys=True)
    # Only document features needed for deterministic resumption; original
    # sentence cache remains hash-pinned.
    torch.save(docs,OUT/"document-features.pt")
    model=OccurrencePlan()
    st=model.load_state_dict(torch.load(R85/"weights.pt",map_location="cpu",weights_only=True),strict=False)
    assert not st.unexpected_keys and all(n.startswith("occ_") for n in st.missing_keys)
    for name,t in model.named_parameters():t.requires_grad_(name.startswith("occ_"))
    opt=torch.optim.AdamW([p for p in model.parameters() if p.requires_grad],lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    used=collections.Counter();train=rows+docs;cache={}
    for step in range(a.steps):
        model.train();loss=[]
        picked=[int(i) for i in rng.choice(len(rows),4,replace=False)]+[len(rows)+int(i) for i in rng.choice(len(docs),4,replace=False)]
        for i in picked:
            e=train[i]
            if i not in cache:cache[i]=variants(e["program"],e["slots"],int(e["row"]["id"][:8],16))
            ng=cache[i];selected=[ng[j] for j in rng.choice(len(ng),min(2,len(ng)),replace=False)] if ng else []
            z=model.occ_loss(e,rng,selected)
            if z is not None:loss.append(z);used["document" if i>=len(rows) else "sentence"]+=1
        if not loss:continue
        v=torch.stack(loss).mean()
        if not torch.isfinite(v):raise ValueError("nonfinite occurrence objective")
        opt.zero_grad();v.backward();nn.utils.clip_grad_norm_([p for p in model.parameters() if p.requires_grad],2.);opt.step()
        if (step+1)%80==0:
            print("occurrence fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),OUT/f"checkpoint-{step+1}.pt")
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={k:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for k,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"planner.json"
    with artifact.open("x",encoding="utf8") as h:json.dump(dict(schema="ALR-NATIVE-TREE-PLAN-2",logic_sha256=LOGIC_SHA,graph_sha256=GRAPH_SHA,tensors=tensors),h,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=a.steps,sentence_rows=len(rows),document_rows=len(docs),training_draws=dict(used),folio_manifest_sha256=MANIFEST,train_features_sha256=FEATURE_SHA,document_manifest_sha256=sha((OUT/"document-manifest.json").read_bytes()),document_features_sha256=sha((OUT/"document-features.pt").read_bytes()),initial_sha256=f["weights_sha256"],weights_sha256=sha(w.read_bytes()),export_sha256=sha(artifact.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),official_validation_read=False,limitations=["Projected local mention labels are weak source alignments, not independent semantic proof.","No development labels used in fitting."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as h:json.dump(report,h,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
