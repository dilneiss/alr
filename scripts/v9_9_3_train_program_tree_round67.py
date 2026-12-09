#!/usr/bin/env python3
"""Whole-program contrastive verification, with human source-span supervision.

Learn complete program trees, not answer classes. Negatives change annotated
operations, ordered operands, bindings and intermediate references. Compare
on the exact frozen round-66 beams without injecting a gold candidate.
Arithmetic execution is never promoted to semantic verification.
"""
import argparse,collections,decimal,json,random,math
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_joint_numeric_program_round66 import (
    ROOT,DIR,MANIFEST,ROLE_FREEZE,ArcParser,SpanGraph,checked,sha,read,raw_eligible,
    capture,SPAN_REPORT,template,score_result,support
)
from v9_9_3_freeze_numeric_programs_round65 import OPS,CONSTANTS
OUT=ROOT/"target/round67"
PRIOR="f006fc9fc024a5e0ba8e3851b9feeb005d0213422eac007e8c4390cbfde6df88"
SEED=107

def resolve_program(row,program):
    lookup={(a["record"],a["start"],a["end"]):i for i,a in enumerate(row["numbers"])}
    result=[]
    for j,s in enumerate(program):
        args=[]
        for a in s["args"]:
            k=a["kind"]
            if k=="source":args.append(("pointer",lookup[(a["record"],a["start"],a["end"])]))
            elif k=="constant":args.append(("constant",a["value"]))
            elif k=="step" and 0<=a["index"]<j:args.append(("step",a["index"]))
            else:raise ValueError("unsupported operand")
        result.append((s["op"],tuple(args)))
    return tuple(result)

def gold_program(row,rng):
    return tuple((s["op"],tuple(("pointer",int(rng.choice(a["pointers"]))) if a["kind"]=="number" else ("constant",a["value"]) if a["kind"]=="constant" else ("step",a["index"]) for a in s["args"])) for s in row["program"])

def signature(p):
    # Only compare explicit program structure. Commutative operations
    # have interchangeable children; do not train their order as a negative.
    steps=[]
    for op,args in p:
        children=[steps[v] if k=="step" else (k,v) for k,v in args]
        if op in ("add","multiply"):children.sort(key=repr)
        steps.append((op,*children))
    return steps[-1]

def exact_result(row,p):
    """Training-only filter for algebraically/effectively equal negatives."""
    from fractions import Fraction
    values=[]
    try:
        for op,args in p:
            a,b=[values[v] if k=="step" else Fraction(decimal.Decimal(row["numbers"][v]["value"])) if k=="pointer" else Fraction(v) for k,v in args]
            if isinstance(a,bool) or isinstance(b,bool):return None
            if op=="add":z=a+b
            elif op=="subtract":z=a-b
            elif op=="multiply":z=a*b
            elif op=="divide":z=a/b
            elif op=="greater":z=a>b
            else:return None
            values.append(z)
        return values[-1]
    except (ZeroDivisionError,IndexError,ValueError):return None

def negatives(row,p,rng):
    expected=exact_result(row,p)
    if expected is None:return []
    pool=[]
    def add(q):
        q=tuple(q)
        if signature(q)==signature(p) or q in pool:return
        ans=exact_result(row,q)
        if ans is None or (type(ans)==type(expected) and ans==expected):return
        pool.append(q)
    for i,(op,args) in enumerate(p):
        for other in OPS:
            if op!=other and (other!="greater" or i==len(p)-1):
                q=list(p);q[i]=(other,args);add(q)
        if op not in ("add","multiply"):
            q=list(p);q[i]=(op,args[::-1]);add(q)
        for j,(kind,value) in enumerate(args):
            if kind=="pointer":
                n=row["numbers"][value]
                # Hard negatives in the same source record, or other
                # records with another participant, period or measure.
                candidates=list(range(len(row["numbers"])))
                same=[k for k in candidates if row["numbers"][k]["record"]==n["record"] and k!=value]
                other=[k for k in candidates if row["numbers"][k]["record"]!=n["record"]]
                indices=[]
                for group in (same,other):
                    if group:indices.extend(rng.choice(group,min(3,len(group)),replace=False).tolist())
                choices=[("pointer",k) for k in indices]
            elif kind=="step":choices=[("step",k) for k in range(i) if k!=value]
            else:choices=[("constant",int(k)) for k in rng.choice([k for k in CONSTANTS if k!=value],3,replace=False)]
            for choice in choices:
                a=list(args);a[j]=choice;q=list(p);q[i]=(op,tuple(a));add(q)
    if len(p)>1:add(p[:-1])
    return pool

class ProgramVerifier(nn.Module):
    def __init__(self,kind):
        super().__init__();self.kind=kind
        self.query=nn.Linear(128,96);self.key=nn.Linear(128,96);self.val=nn.Linear(128,96)
        self.context=nn.Sequential(nn.Linear(96*4+2,128),nn.GELU(),nn.Linear(128,96))
        self.center=nn.Linear(128+6,96)
        self.op=nn.Embedding(len(OPS),32)
        self.constant=nn.Embedding(len(CONSTANTS),96)
        self.compose=nn.Sequential(nn.Linear(96*4+32,192),nn.GELU(),nn.Linear(192,96),nn.LayerNorm(96))
        self.local=nn.Sequential(nn.Linear(96*4+32,96),nn.GELU(),nn.Linear(96,1))
        self.root=nn.Sequential(nn.Linear(96*3,128),nn.GELU(),nn.Linear(128,1))
        self.flat=nn.GRU(96+32,96,batch_first=True)
    def encode(self,e):
        q=self.query(e["q"]);k=self.key(e["ctx"]);v=self.val(e["ctx"])
        sim=torch.einsum("qd,ntd->nqt",F.normalize(q,dim=-1),F.normalize(k,dim=-1))
        w=(sim*4+e["exact"]*2).masked_fill(~e["mask"][:,None],-1e4).softmax(-1)
        a=w@v;x=q[None].expand_as(a)
        f=torch.stack(((w*sim).sum(-1),(w*e["exact"]).sum(-1)),-1)
        local=self.context(torch.cat((x,a,x-a,x*a,f),-1))
        h=self.center(torch.cat((e["center"],e["numeric"]),-1))
        att=(local*h[:,None]).sum(-1).softmax(-1)
        reps=h+(att[:,:,None]*local).sum(1)
        return q,reps
    def score(self,enc,p):
        q,reps=enc;steps=[];local_scores=[];linear=[]
        query=q.mean(0)
        for op,args in p:
            operands=[]
            for kind,value in args:
                if kind=="pointer":operands.append(reps[value])
                elif kind=="constant":operands.append(self.constant.weight[CONSTANTS.index(value)])
                else:operands.append(steps[value])
            a,b=operands;operation=self.op.weight[OPS.index(op)]
            if op in ("add","multiply"):
                # Explicitly symmetric for commutative arithmetic.
                x,y=a+b,(a-b).abs()
            else:x,y=a,b
            f=torch.cat((x,y,a*b,query,operation))
            node=self.compose(f);steps.append(node)
            local_scores.append(self.local(f).squeeze())
            linear.append(torch.cat((node,operation)))
        root=steps[-1]
        if self.kind=="flat":_,h=self.flat(torch.stack(linear)[None]);root=h[0,0]
        support=torch.stack(steps).mean(0)
        return self.root(torch.cat((root,query,support))).squeeze()+torch.stack(local_scores).mean()

def main():
    ap=argparse.ArgumentParser();ap.add_argument("--kind",choices=("tree","flat"),default="tree");ap.add_argument("--steps",type=int,default=280);args=ap.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    previous=json.loads(checked(ROOT/"target/round66/joint-program/results.json",PRIOR))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",frozen["mapping_sha256"]))
    sd=ROOT/"target/round63b/whole";sr=json.loads(checked(sd/"results.json",SPAN_REPORT));checked(sd/"weights.pt",sr["weights_sha256"])
    encoder=SpanGraph(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"whole")
    encoder.load_state_dict(torch.load(sd/"weights.pt",map_location="cpu",weights_only=True));encoder.eval()
    train=read(DIR/"train-text.jsonl",manifest["partitions"]["train"]["sha256"])
    dev=read(DIR/"dev-text.jsonl",manifest["partitions"]["dev"]["sha256"])
    train=[r for r in train if r["eligible"] and raw_eligible(r)]
    data=capture(train+dev,encoder,mapping["vocab"]);tr=data[:len(train)];dv=data[len(train):]
    model=ProgramVerifier(args.kind);optimizer=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=np.random.default_rng(SEED)
    used=0;contrast=0
    for step in range(args.steps):
        model.train();loss=[]
        for i in rng.choice(len(tr),12,replace=False):
            e=tr[i];row=e["row"];p=gold_program(row,rng);neg=negatives(row,p,rng)
            if not neg:continue
            chosen=[neg[k] for k in rng.choice(len(neg),min(5,len(neg)),replace=False)]
            enc=model.encode(e)
            scores=torch.stack([model.score(enc,q) for q in [p]+chosen])
            loss.append(-scores.log_softmax(0)[0]);used+=1;contrast+=len(chosen)
        if not loss:continue
        v=torch.stack(loss).mean();optimizer.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);optimizer.step()
        if (step+1)%50==0:print(args.kind,"step",step+1,float(v.detach()),flush=True)
    out=OUT/args.kind;out.mkdir(parents=True,exist_ok=False)
    model.eval();weight=out/"weights.pt";torch.save(model.state_dict(),weight)
    model.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True));assert all(torch.isfinite(v).all().item() for v in model.state_dict().values())
    old=previous["observations"];assert [r["id"] for r in dev]==[o["id"] for o in old]
    obs=[]
    with torch.no_grad():
        for r,e,prior in zip(dev,dv,old,strict=True):
            ranked=[]
            if e is not None:
                enc=model.encode(e)
                for j,p in enumerate(prior["proposals"]):
                    if not p["raw"].get("arithmetic_verified"):continue
                    try:program=resolve_program(r,p["proposal"]["program"]);score=float(model.score(enc,program))
                    except (KeyError,ValueError,IndexError):continue
                    ranked.append(dict(index=j,score=score))
            ranked.sort(key=lambda x:(-x["score"],x["index"]))
            selected=prior["proposals"][ranked[0]["index"]] if ranked else None
            good=selected is not None and score_result(selected["raw"],r["gold_answer"])
            grounded=selected is not None and support(r,selected["raw"])[1]
            obs.append(dict(id=r["id"],correct=good,correct_with_gold_support=good and grounded,prior_correct=prior["correct"],selected=selected,ranked=ranked))
    metrics=dict(rows=len(obs),correct=sum(o["correct"] for o in obs),correct_with_gold_support=sum(o["correct_with_gold_support"] for o in obs),executed=sum(o["selected"] is not None for o in obs),
        recovered=sum(o["correct"] and not o["prior_correct"] for o in obs),regressed=sum(o["prior_correct"] and not o["correct"] for o in obs))
    report=dict(development_only=True,promotion_eligible=False,official_validation_read=False,official_test_read=False,kind=args.kind,seed=SEED,steps=args.steps,device="cpu",torch_version=torch.__version__,source_sha256=sha(Path(__file__).read_bytes()),manifest_sha256=MANIFEST,span_report_sha256=SPAN_REPORT,prior_report_sha256=PRIOR,weights_sha256=sha(weight.read_bytes()),train_contrasts=contrast,train_positive_draws=used,metrics=metrics,observations=obs,
        limitations=["Train mutations have differing arithmetic outcomes, not independently annotated semantic contradictions.","Frozen beam oracle remains 73; reranking cannot recover absent programs.","Previously exposed company-disjoint FinQA development; not sealed qualification.","Whole-program score is not a semantic verifier or production authority."])
    dest=out/"results.json"
    with dest.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print(args.kind,metrics,sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
