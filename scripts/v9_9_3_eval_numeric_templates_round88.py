#!/usr/bin/env python3
"""Frozen complete-program template inference and paired development evaluation.

Only the explicitly selected rank mode receives the pre-existing R72 beam;
raw mode receives exclusively original documents and questions. No primary
or official holdout labels are opened.
"""
import argparse,json,subprocess
from pathlib import Path
import v9_9_3_eval_native_program_round74 as ev
from v9_9_3_train_numeric_templates_round88 import OUT,ROOT
BASE=ROOT/"target/round80/verifier.json"
BASE_SHA="54a57e4a453350b6d9c5735645bdd874534ff8ce3b57e1bd126a7466962f528d"
EXE=OUT/"native-numeric-template.exe"

def run(dest,inputs):
    f=json.loads((OUT/"freeze.json").read_bytes())
    ev.checked(BASE,BASE_SHA);ev.checked(OUT/"planner.json",f["export_sha256"]);ev.checked(ev.GRAPH,ev.GRAPH_SHA)
    ev.write_lines(dest/"inputs.jsonl",inputs)
    with (dest/"inputs.jsonl").open("rb") as src,(dest/"outputs.jsonl").open("xb") as out,(dest/"stderr.txt").open("xb") as err:
        subprocess.run([str(EXE),str(ev.GRAPH),ev.GRAPH_SHA,str(BASE),BASE_SHA,str(OUT/"planner.json"),f["export_sha256"]],stdin=src,stdout=out,stderr=err,check=True)
    rows=[json.loads(l) for l in (dest/"outputs.jsonl").read_bytes().splitlines()]
    assert len(rows)==len(inputs) and all(r["semantic_verified"] is False and r["action_authorized"] is False for r in rows)
    ev.write_json(dest/"prediction-freeze.json",dict(outputs_sha256=ev.sha((dest/"outputs.jsonl").read_bytes()),gold_sent_to_executable=False))
    return rows

def main():
    p=argparse.ArgumentParser();p.add_argument("--mode",choices=("raw","rank","tables","parity"),required=True);a=p.parse_args()
    f=json.loads((OUT/"freeze.json").read_bytes());assert f["train_only"]
    dest=OUT/("native-"+a.mode);dest.mkdir(exist_ok=False)
    ev.write_json(dest/"freeze.json",dict(mode=a.mode,development_only=True,promotion_eligible=False,binary_sha256=ev.sha(EXE.read_bytes()),graph_sha256=ev.GRAPH_SHA,base_sha256=BASE_SHA,planner_sha256=f["export_sha256"],source_sha256=ev.sha(Path(__file__).read_bytes()),manifest_sha256=f["manifest_sha256"]))
    if a.mode in ("raw","rank"):
        ev.run=run;ev.evaluate_numeric(a.mode,dest);return
    if a.mode=="tables":
        data=ROOT/"target/round77/finqa-expanded-v2"
        m=json.loads(ev.checked(data/"manifest.json",f["manifest_sha256"]))
        rows=ev.read(data/"dev-tables.jsonl",m["partitions"]["dev-tables"]["sha256"])
        rs=run(dest,[dict(kind="raw",question=r["question"],records=[{k:v for k,v in rec.items() if k in ("id","text","sha256")} for rec in r["records"]]) for r in rows])
        obs=[]
        for r,v in zip(rows,rs,strict=True):
            candidates=v.get("candidates",[]);first=candidates[0] if candidates else None
            correct=bool(first and ev.score_result(first["replay"],r["gold_answer"]))
            obs.append(dict(id=r["id"],correct=correct,correct_with_gold_support=bool(correct and ev.support(r,first["replay"])[1]),executed=first is not None,oracle=any(ev.score_result(x["replay"],r["gold_answer"]) for x in candidates),error=v.get("error"),selected=first))
        metrics={k:sum(r[k] for r in obs) for k in ("correct","correct_with_gold_support","executed","oracle")};metrics["rows"]=len(obs)
        ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,development_only=True,promotion_eligible=False));print(a.mode,metrics,flush=True);return
    import torch
    from v9_9_3_train_numeric_templates_round88 import TemplatePlan,load_training,augment,bound_program
    from v9_9_3_train_program_tree_round67 import resolve_program
    torch.set_num_threads(4)
    ev.checked(OUT/"weights.pt",f["weights_sha256"]);ev.checked(OUT/"inventory.json",f["inventory_sha256"])
    inventory=json.loads((OUT/"inventory.json").read_bytes())
    shapes=[tuple((o,tuple(a),tuple(b)) for o,a,b in s) for s in inventory["templates"]]
    lookup={s:i for i,s in enumerate(shapes)}
    eligible=set(inventory["train_ids"])
    data=sorted((e for e in load_training() if e["row"]["id"] in eligible),key=lambda e:ev.sha(("template-parity:"+e["row"]["id"]).encode()))[:48]
    model=TemplatePlan(len(shapes));model.load_state_dict(torch.load(OUT/"weights.pt",map_location="cpu",weights_only=True));model.eval()
    rs=run(dest,[dict(kind="raw",question=e["row"]["question"],records=[{k:v for k,v in r.items() if k in ("id","text","sha256")} for r in e["row"]["records"]]) for e in data])
    obs=[]
    with torch.no_grad():
        for e,r in zip(data,rs,strict=True):
            en=model.encode(augment(e));errors=[];bad=0
            for c in r.get("candidates",[]):
                try:
                    shape,assignment=bound_program(resolve_program(e["row"],c["proposal"]["program"]))
                    t=lookup[shape]
                except (KeyError,ValueError,IndexError):
                    bad+=1;continue
                expected=float(model.score(en,t,shape,model.binding(en,t,len(assignment)),assignment))
                errors.append(abs(expected-c["proposal"]["score"]))
            obs.append(dict(id=e["row"]["id"],compared=len(errors),invalid=bad,max_error=max(errors) if errors else None,error=r.get("error")))
    metrics=dict(rows=len(obs),compared=sum(x["compared"] for x in obs),invalid=sum(x["invalid"] for x in obs),max_score_error=max((x["max_error"] for x in obs if x["max_error"] is not None),default=None))
    ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,train_only=True));print(a.mode,metrics,flush=True)
if __name__=="__main__":main()
