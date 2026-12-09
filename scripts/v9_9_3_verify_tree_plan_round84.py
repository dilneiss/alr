#!/usr/bin/env python3
"""Training-only numerical audit of native planner score and span identity."""
import json,subprocess
from pathlib import Path
import torch
from v9_9_3_train_tree_plan_round84 import TreePlan,OUT,ROOT,LOGIC,FEATURE_SHA,checked,sha,VOCAB
from v9_9_3_eval_tree_plan_round84 import run
from v9_9_3_eval_native_logic_verifier_round82 import ev

def main():
    torch.set_num_threads(4)
    f=json.loads((OUT/"freeze.json").read_bytes());checked(LOGIC/"train-features.pt",FEATURE_SHA);checked(OUT/"weights.pt",f["weights_sha256"])
    rows=torch.load(LOGIC/"train-features.pt",map_location="cpu",weights_only=True)
    rows=sorted(rows,key=lambda e:sha(("tree-plan-parity:"+e["row"]["id"]).encode()))[:48]
    model=TreePlan();model.load_state_dict(torch.load(OUT/"weights.pt",weights_only=True,map_location="cpu"));model.eval()
    dest=OUT/"training-parity";dest.mkdir(exist_ok=False)
    rs=run(OUT,dest,[dict(kind="raw",text=e["row"]["text"]) for e in rows])
    obs=[]
    with torch.no_grad():
        for e,r in zip(rows,rs,strict=True):
            enc=model.encode(e);err=[];missing=0;bad=0
            for p in r.get("candidates",[]):
                tree=model.teacher(enc,p["program"])
                if tree is None:bad+=1;continue
                b=model.binding(enc,tree[1])
                try:a=[e["pool"].index(tuple(p["bindings"][VOCAB[t]]["token_range"])) for t in b[0]]
                except (KeyError,ValueError):missing+=1;continue
                err.append(abs(float(model.complete_score(enc,tree,b,a))-p["score"]))
            obs.append(dict(id=e["row"]["id"],compared=len(err),missing_span=missing,invalid_tree=bad,max_error=max(err) if err else None,error=r.get("error")))
    metrics=dict(rows=len(obs),compared=sum(x["compared"] for x in obs),missing_span=sum(x["missing_span"] for x in obs),invalid_tree=sum(x["invalid_tree"] for x in obs),max_error=max((x["max_error"] for x in obs if x["max_error"] is not None),default=None))
    ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,train_only=True,promotion_eligible=False,weights_sha256=f["weights_sha256"],binary_sha256=sha((OUT/"native-tree-plan.exe").read_bytes())))
    print(metrics,flush=True)
if __name__=="__main__":main()
