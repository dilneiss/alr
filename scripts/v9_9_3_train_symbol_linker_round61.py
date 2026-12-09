#!/usr/bin/env python3
"""Learn cross-source symbol identity from human FOLIO annotations.

The compiler is frozen. Slot vectors during training are teacher-forced
against annotated formulae; development slots are decoded from raw text.
Complete-link graph partitions are proposals, not semantic proofs.
"""
import collections,json,random,subprocess
from pathlib import Path
import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_train_proposition_compiler_round59 import (
    Compiler,ArcParser,ROOT,DIR,MANIFEST,ROLE_FREEZE,checked,sha,words,grams,MAX_GRAMS,IDS,abstract,load
)

REPORT_SHA="60c38b85c36f10405d9b4261f39556cd3a2aa7db01780ddfc6ad709120178bec"
OUT=ROOT/"target/round61/symbol-linking"
SEED=107
GOLD={"True":"true","False":"false","Uncertain":"unknown"}

class Linker(nn.Module):
    def __init__(self):
        super().__init__()
        self.network=nn.Sequential(nn.Linear(131,96),nn.GELU(),nn.Linear(96,32),nn.GELU(),nn.Linear(32,2))
    def forward(self,x):return self.network(x)

def slot_features(a,b):
    x=np.array(a["vector"],dtype=np.float32);y=np.array(b["vector"],dtype=np.float32)
    return np.concatenate((np.abs(x-y),x*y,np.array([x@y,float(a["surface"].casefold()==b["surface"].casefold()),float(a["slot"].startswith("s"))],dtype=np.float32)))

@torch.no_grad()
def extract_training(model,rows,wordmap):
    grouped=collections.defaultdict(list)
    for r in rows:
        if "ast" not in r:continue
        ts=words(r["text"])
        if not 1<=len(ts)<=64:continue
        try:program,slots=abstract(r["ast"])
        except ValueError:continue
        w=torch.tensor([[2]+[wordmap.get(t[0].casefold(),1) for t in ts]])
        c=torch.tensor([[[0]*MAX_GRAMS]+[grams(t[0]) for t in ts]])
        key,val,mask,state=model.encode(w,c,torch.ones_like(w,dtype=torch.bool))
        prev=torch.tensor([IDS["bos"]]);seen=set()
        for t in program:
            _,state,slot,anchor=model.step(prev,state,key,val,mask)
            if t in slots and t not in seen:
                seen.add(t);i=int(anchor[0].argmax())
                grouped[r["story"]].append(dict(row=r["id"],slot=t,symbol=slots[t][1],surface=ts[i][0],vector=F.normalize(slot[0],dim=0).tolist()))
            prev=torch.tensor([IDS[t]])
    return grouped

def pairs(groups):
    for story,slots in groups.items():
        for i,a in enumerate(slots):
            for b in slots[i+1:]:
                if a["row"]==b["row"] or a["slot"][0]!=b["slot"][0]:continue
                yield story,a,b,int(a["symbol"]==b["symbol"])

def train(groups):
    records=list(pairs(groups))
    # Within-story negative examples only. Different stories can denote
    # the same real relation, so cross-story mismatches are not negatives.
    x=torch.tensor(np.stack([slot_features(a,b) for _,a,b,_ in records]))
    y=torch.tensor([v for *_,v in records],dtype=torch.long)
    by=[torch.where(y==i)[0].numpy() for i in range(2)]
    rng=np.random.default_rng(SEED);model=Linker()
    opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01)
    for step in range(400):
        ix=np.concatenate([rng.choice(k,128,replace=len(k)<128) for k in by])
        opt.zero_grad();loss=F.cross_entropy(model(x[ix]),y[ix]);loss.backward();opt.step()
        if (step+1)%100==0:print("link",step+1,float(loss.detach()),flush=True)
    return model.eval(),dict(pairs=len(records),positive=int(y.sum()),negative=len(records)-int(y.sum()))

def parse_slots(program):
    """Derive arity from the predicted grammar, not gold formulae."""
    arity={};i=0
    def node():
        nonlocal i
        op=program[i];i+=1
        if op in ("all","some","not"):node()
        elif op in ("and","or","xor","imp","iff"):node();node()
        elif op in ("a1","a2","a3"):
            n=int(op[1]);p=program[i];i+=1
            if p in arity and arity[p]!=n:raise ValueError("mixed arity")
            arity[p]=n
            for t in program[i:i+n]:
                if t.startswith("k"):arity[t]=0
            i+=n
        else:raise ValueError("opcode")
    node()
    if i!=len(program):raise ValueError("trailing")
    return arity

def candidates(case,rows,observations):
    slots=[];progs={};keys=case["premises"]+[case["claim"]]
    for j,key in enumerate(keys):
        r=rows[key];o=observations[key];pred=o["prediction"]
        if pred is None:return None
        try:arity=parse_slots(pred["program"])
        except (IndexError,ValueError):return None
        if set(arity)!=set(pred["bindings"]):return None
        progs[j]=pred["program"]
        ts=words(r["text"])
        for slot,bind in sorted(pred["bindings"].items()):
            i=bind["token"]
            if not 0<=i<len(ts) or not ts[i][0].replace("_","").isalnum():return None
            slots.append(dict(record=j,row=key,slot=slot,arity=arity[slot],token=i,surface=ts[i][0],vector=pred["vectors"][slot]))
    return slots,progs

@torch.no_grad()
def partitions(slots,model):
    """Two explicit alternatives: exact surface identity vs learned links.
    Complete-link prevents chain merges when one cross edge disagrees.
    Two different slots within a single sentence may never merge.
    """
    pairs=[]
    for i,a in enumerate(slots):
        for j,b in enumerate(slots[i+1:],i+1):
            if a["record"]==b["record"] or a["slot"][0]!=b["slot"][0] or a["arity"]!=b["arity"]:continue
            pairs.append((i,j,slot_features(a,b),a["surface"].casefold()==b["surface"].casefold()))
    if pairs:
        logits=model(torch.tensor(np.stack([p[2] for p in pairs]))).softmax(1)[:,1].tolist()
    else:logits=[]
    def cluster(learned):
        groups={i:{i} for i in range(len(slots))};owner=list(range(len(slots)))
        positive={(i,j):p if learned else float(exact) for (i,j,_,exact),p in zip(pairs,logits) if (p>=.5 if learned else exact)}
        for (i,j),_ in sorted(positive.items(),key=lambda v:(-v[1],v[0])):
            a,b=owner[i],owner[j]
            if a==b:continue
            if not all(tuple(sorted((x,y))) in positive for x in groups[a] for y in groups[b]):continue
            groups[a].update(groups.pop(b))
            for x in groups[a]:owner[x]=a
        return owner
    return {"exact_surface_partition":cluster(False),"learned_partition":cluster(True)}

def payload(case,rows,slots,progs,groups):
    keys=case["premises"]+[case["claim"]]
    bindings={(s["record"],s["slot"]):f"l{groups[i]}:p{s['token']}" for i,s in enumerate(slots)}
    records=[]
    for j,k in enumerate(keys):
        text=rows[k]["text"]
        records.append(dict(id=f"r{j}",text=text,sha256=sha(text.encode()),program=[bindings.get((j,t),t) for t in progs[j]]))
    return dict(mode="linked_source",primitive="noul",premises=records[:-1],claims=records[-1:])

def summary(rows):
    return dict(n=len(rows),correct=sum(r["correct"] for r in rows),decisive_correct=sum(r["correct"] and r["state"] in ("true","false") for r in rows),states=dict(collections.Counter(r["state"] for r in rows)))

def main():
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    report=json.loads(checked(ROOT/"target/round59/abstract-104/results.json",REPORT_SHA))
    role=ROOT/"target/round51/role-heads";frozen=json.loads(checked(role/"frozen.json",ROLE_FREEZE));mapping=json.loads(checked(role/"mapping.json",report["mapping_sha256"]))
    compiler=Compiler(ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"])),"abstract")
    weight=ROOT/"target/round59/abstract-104/weights.pt";checked(weight,report["weights_sha256"]);compiler.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True));compiler.eval()
    train_rows=load("train",manifest)
    groups=extract_training(compiler,train_rows,mapping["vocab"])
    model,train_metrics=train(groups)
    OUT.mkdir(parents=True,exist_ok=False)
    w=OUT/"linker.pt";torch.save(model.state_dict(),w)
    model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True));assert all(torch.isfinite(v).all() for v in model.state_dict().values())
    # Diagnostic link evaluation only where predicted program exactly matches
    # annotated shape; all cases (including failed parsing) enter theory scoring.
    dev={r["id"]:r for r in load("dev",manifest)}
    obs={r["id"]:r for r in report["observations"]}
    paired_groups=collections.defaultdict(list)
    for id,o in obs.items():
        if not o["abstract_correct"] or not o["prediction"]:continue
        p=o["prediction"]
        for slot,bind in p["bindings"].items():
            if slot not in o["slots"]:continue
            paired_groups[o["story"]].append(dict(row=id,slot=slot,symbol=o["slots"][slot][1],surface=bind["surface"],vector=p["vectors"][slot]))
    evalpairs=list(pairs(paired_groups));conf={k:[[0,0],[0,0]] for k in ("exact","learned")}
    with torch.no_grad():
        for _,a,b,g in evalpairs:
            p=int(model(torch.tensor(slot_features(a,b))[None]).argmax())
            conf["exact"][g][int(a["surface"].casefold()==b["surface"].casefold())]+=1;conf["learned"][g][p]+=1
    cases=[json.loads(l) for l in checked(DIR/"dev-cases.jsonl",manifest["partitions"]["dev-cases"]["sha256"]).splitlines()]
    outputs={k:[] for k in ("exact_surface_partition","learned_partition","partition_agreement")};inputs={k:[] for k in outputs if k!="partition_agreement"};positions=[]
    for c in cases:
        got=candidates(c,dev,obs)
        for k in outputs:outputs[k].append(dict(id=c["id"],gold=GOLD[c["gold"]],state="missing_program",correct=False))
        if got is None:continue
        slots,progs=got;part=partitions(slots,model);positions.append(len(outputs["learned_partition"])-1)
        for kind,group in part.items():inputs[kind].append(payload(c,dev,slots,progs,group))
    exe=ROOT/"target/research/examples/proposition_program_replay.exe";exe_sha=sha(exe.read_bytes())
    for kind,rows in inputs.items():
        raw="".join(json.dumps(x,ensure_ascii=False)+"\n" for x in rows).encode()
        (OUT/(kind+"-inputs.jsonl")).write_bytes(raw)
        proc=subprocess.run([str(exe)],input=raw,capture_output=True,check=True);results=[json.loads(l) for l in proc.stdout.splitlines()]
        assert len(results)==len(positions)
        for pos,r in zip(positions,results,strict=True):
            assert r["semantic_verified"] is False and r["action_authorized"] is False
            o=outputs[kind][pos];s=r.get("states",[r["status"]])[0];o.update(state=s,correct=s==o["gold"],raw=r)
    for a,b,c in zip(*outputs.values(),strict=True):
        state=a["state"] if a["state"]==b["state"] else "partition_disagreement"
        c.update(state=state,correct=state==c["gold"])
    result=dict(development_only=True,official_validation_read=False,promotion_eligible=False,seed=SEED,source_sha256=sha(Path(__file__).read_bytes()),compiler_report_sha256=REPORT_SHA,compiler_weight_sha256=report["weights_sha256"],manifest_sha256=MANIFEST,linker_weight_sha256=sha(w.read_bytes()),exe_sha256=exe_sha,training=train_metrics,diagnostic_link_pairs=len(evalpairs),link_confusion=conf,metrics={k:summary(v) for k,v in outputs.items()},observations=outputs,limitations=["Teacher-forced slot extraction during fit, predicted slots on dev.","Exact-shape subset is a diagnostic, not overall link accuracy.","Only two partitions tested; agreement does not establish semantic equivalence."])
    with (OUT/"results.json").open("x",encoding="utf8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
    print("link",train_metrics,conf,result["metrics"],sha((OUT/"results.json").read_bytes()),flush=True)

if __name__=="__main__":main()
