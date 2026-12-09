#!/usr/bin/env python3
"""Train hierarchical document composition from complete annotated premises.

Reuse frozen R84 parameters and R76 sentence features. Combine only complete
human FOLIO training premises from the same story; shared symbols are
abstracted once over the conjunction. No conclusion label or dev data is
used. The source span cache is concatenated with exact token offsets.
"""
import argparse,collections,json,random
from pathlib import Path
import numpy as np
import torch
from torch import nn
from v9_9_3_train_tree_plan_round84 import TreePlan,ROOT,LOGIC,LOGIC_SHA,FEATURE_SHA,MANIFEST,GRAPH_SHA,checked,sha,OUT as R84
from v9_9_3_train_proposition_compiler_round59 import DIR,abstract
OUT=ROOT/"target/round85"
SEED=117

def conjunction(asts):
    if len(asts)==1:return asts[0]
    mid=len(asts)//2
    return ["and",conjunction(asts[:mid]),conjunction(asts[mid:])]

def combine(es):
    ast=conjunction([e["row"]["ast"] for e in es])
    try:p,slots=abstract(ast)
    except (ValueError,KeyError):return None
    forms=[];pool=[];features=[];tokens=[];anchors=collections.defaultdict(list)
    anchor_kinds=collections.defaultdict(list)
    for e in es:
        offset=len(forms);start=len(pool)
        forms+=e["forms"];pool.extend((a+offset,b+offset) for a,b in e["pool"])
        features.append(e["span"]);tokens.append(e["tok"])
        for slot,idx in e["targets"].items():
            symbol=tuple(e["slots"][slot])
            anchors[symbol].extend(start+i for i in idx)
            anchor_kinds[symbol].append(e["anchor_kind"][slot])
    if not 1<=len(forms)<=256 or len(pool)>2048:return None
    targets={k:sorted(set(anchors[tuple(v)])) for k,v in slots.items() if anchors[tuple(v)]}
    kinds={k:("surface" if all(s=="surface" for s in anchor_kinds[tuple(slots[k])]) else "weak_prior") for k in targets}
    source_ids=[e["row"]["id"] for e in es]
    return dict(row=dict(id=sha(json.dumps(source_ids).encode()),story=es[0]["row"]["story"],text=" ".join(e["row"]["text"] for e in es),ast=ast,source_ids=source_ids),forms=forms,pool=pool,tok=torch.cat(tokens),span=torch.cat(features),program=p,slots=slots,targets=targets,anchor_kind=kinds)

def documents(rows):
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    cases=[json.loads(l) for l in checked(DIR/"train-cases.jsonl",manifest["partitions"]["train-cases"]["sha256"]).splitlines()]
    index={e["row"]["id"]:e for e in rows};seen=set();out=[]
    for c in cases:
        ids=c["premises"]
        if len(ids)<2 or len(set(ids))!=len(ids) or any(i not in index for i in ids):continue
        key=tuple(ids)
        if key in seen:continue
        seen.add(key)
        es=[index[i] for i in ids]
        if len({e["row"]["story"] for e in es})!=1 or es[0]["row"]["story"]!=c["story"]:continue
        d=combine(es)
        if d:out.append(d)
    return out

def main():
    p=argparse.ArgumentParser();p.add_argument("--steps",type=int,default=320);a=p.parse_args()
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);torch.manual_seed(SEED);random.seed(SEED)
    checked(LOGIC/"train-features.pt",FEATURE_SHA)
    f=json.loads((R84/"freeze.json").read_bytes());checked(R84/"weights.pt",f["weights_sha256"]);assert f["train_only"]
    rows=torch.load(LOGIC/"train-features.pt",map_location="cpu",weights_only=True)
    docs=documents(rows)
    if not docs:raise ValueError("no eligible complete training documents")
    OUT.mkdir(parents=True,exist_ok=False)
    torch.save(docs,OUT/"document-features.pt")
    record=[dict(id=e["row"]["id"],story=e["row"]["story"],sources=e["row"]["source_ids"],tokens=len(e["forms"]),formula=e["program"],anchors=e["targets"]) for e in docs]
    with (OUT/"document-manifest.json").open("x",encoding="utf8") as h:json.dump(record,h,sort_keys=True)
    print("documents",len(docs),"long",sum(len(e["forms"])>64 for e in docs),"max",max(len(e["forms"]) for e in docs),flush=True)
    from v9_9_3_train_logic_verifier_round82 import variants
    negs=[variants(e["program"],e["slots"],int(e["row"]["id"][:8],16)) for e in docs]
    model=TreePlan();model.load_state_dict(torch.load(R84/"weights.pt",map_location="cpu",weights_only=True))
    opt=torch.optim.AdamW(model.parameters(),lr=.00045,weight_decay=.01);rng=np.random.default_rng(SEED)
    used=collections.Counter()
    for step in range(a.steps):
        model.train();loss=[]
        for i in rng.choice(len(docs),min(4,len(docs)),replace=False):
            ng=negs[i];chosen=[ng[j] for j in rng.choice(len(ng),min(2,len(ng)),replace=False)] if ng else []
            z=model.loss(docs[i],rng,chosen)
            if z is not None:loss.append(z);used["document"]+=1
        # Preserve the sentence task; never fit on the development losses.
        for i in rng.choice(len(rows),4,replace=False):
            z=model.loss(rows[i],rng,[])
            if z is not None:loss.append(z);used["sentence"]+=1
        if not loss:continue
        v=torch.stack(loss).mean()
        if not torch.isfinite(v):raise ValueError("nonfinite document objective")
        opt.zero_grad();v.backward();nn.utils.clip_grad_norm_(model.parameters(),2.);opt.step()
        if (step+1)%40==0:
            print("document plan fit",step+1,float(v.detach()),flush=True)
            torch.save(dict(model=model.state_dict(),optimizer=opt.state_dict(),rng=rng.bit_generator.state,torch_rng=torch.get_rng_state(),step=step+1),OUT/f"checkpoint-{step+1}.pt")
    model.eval();w=OUT/"weights.pt";torch.save(model.state_dict(),w);model.load_state_dict(torch.load(w,map_location="cpu",weights_only=True))
    tensors={k:dict(shape=list(t.shape),values=t.detach().flatten().tolist()) for k,t in model.state_dict().items()}
    assert all(torch.isfinite(t).all() for t in model.state_dict().values())
    artifact=OUT/"planner.json"
    with artifact.open("x",encoding="utf8") as h:json.dump(dict(schema="ALR-NATIVE-TREE-PLAN-1",logic_sha256=LOGIC_SHA,graph_sha256=GRAPH_SHA,tensors=tensors),h,sort_keys=True,separators=(",",":"),allow_nan=False)
    report=dict(development_only=True,promotion_eligible=False,train_only=True,seed=SEED,steps=a.steps,train_rows=len(rows),document_rows=len(docs),document_stories=len({e["row"]["story"] for e in docs}),long_documents=sum(len(e["forms"])>64 for e in docs),training_draws=dict(used),folio_manifest_sha256=MANIFEST,train_features_sha256=FEATURE_SHA,document_manifest_sha256=sha((OUT/"document-manifest.json").read_bytes()),document_features_sha256=sha((OUT/"document-features.pt").read_bytes()),initial_sha256=f["weights_sha256"],weights_sha256=sha(w.read_bytes()),export_sha256=sha(artifact.read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),official_validation_read=False,limitations=["Conjunctions of independently annotated complete premises, not human discourse/coreference annotations.","Weak span alignment and formal non-equivalence contrast; no final semantic verification."])
    with (OUT/"freeze.json").open("x",encoding="utf8") as h:json.dump(report,h,sort_keys=True)
    print(report,flush=True)
if __name__=="__main__":main()
