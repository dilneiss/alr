#!/usr/bin/env python3
"""Evaluate frozen hierarchical planner through native raw Decisions.

Development only. Reuses the same input inventory as R83; compare every
individual outcome, never fit on these labels. No primary labels are used
by inference or selection. The primary benchmark is opened only after
frozen development qualification, by explicit --mode main.
"""
import argparse,collections,json,subprocess
from pathlib import Path
import v9_9_3_eval_native_logic_verifier_round82 as ev
from v9_9_3_train_proposition_compiler_round59 import abstract
ROOT=ev.ROOT
def run(out,dest,inputs):
    f=json.loads((out/"freeze.json").read_bytes())
    l=json.loads((ev.LINKER/"freeze.json").read_bytes())
    logic=json.loads((ev.LOGIC/"freeze.json").read_bytes())
    ev.checked(out/"planner.json",f["export_sha256"])
    ev.checked(ev.LOGIC/"logic.json",logic["artifact_sha256"])
    ev.checked(ev.LINKER/"linker.json",l["export_sha256"])
    ev.checked(ev.ev.GRAPH,ev.ev.GRAPH_SHA)
    args=[str(out/"native-tree-plan.exe"),str(ev.ev.GRAPH),ev.ev.GRAPH_SHA,str(ev.LOGIC/"logic.json"),logic["artifact_sha256"],str(ev.LINKER/"linker.json"),l["export_sha256"],"--tree-planner",str(out/"planner.json"),f["export_sha256"]]
    if out.name in ("round85","round86"):args.append("--document-tree")
    ev.ev.write_lines(dest/"inputs.jsonl",inputs)
    with (dest/"inputs.jsonl").open("rb") as src,(dest/"outputs.jsonl").open("xb") as dst,(dest/"stderr.txt").open("xb") as err:
        subprocess.run(args,stdin=src,stdout=dst,stderr=err,check=True)
    rs=[json.loads(l) for l in (dest/"outputs.jsonl").read_bytes().splitlines()]
    assert len(rs)==len(inputs) and all(not r["semantic_verified"] and not r["action_authorized"] for r in rs)
    ev.ev.write_json(dest/"prediction-freeze.json",dict(outputs_sha256=ev.ev.sha((dest/"outputs.jsonl").read_bytes()),gold_sent_to_executable=False))
    return rs

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--round",type=int,choices=(84,85,86),required=True)
    p.add_argument("--mode",choices=("shape","folio","contract","science","main"),required=True)
    a=p.parse_args()
    out=ROOT/f"target/round{a.round}"
    f=json.loads((out/"freeze.json").read_bytes())
    assert f["train_only"] is True and not f["promotion_eligible"]
    dest=out/("native-"+a.mode);dest.mkdir(exist_ok=False)
    ev.ev.write_json(dest/"freeze.json",dict(development_only=True,promotion_eligible=False,mode=a.mode,binary_sha256=ev.ev.sha((out/"native-tree-plan.exe").read_bytes()),planner_sha256=f["export_sha256"],planner_weights_sha256=f["weights_sha256"],graph_sha256=ev.ev.GRAPH_SHA,source_sha256=ev.ev.sha(Path(__file__).read_bytes()),document_tree=a.round>=85))
    if a.mode=="main":
        def runner(d,inputs):
            rs=run(out,d,inputs)
            (d/"prediction-freeze.json").rename(d/"native-prediction-freeze.json")
            return rs
        ev.ev.run=runner;ev.ev.evaluate_main(dest);return
    if a.mode=="shape":
        inputs=[json.loads(l) for l in (ev.LOGIC/"native-parity/inputs.jsonl").read_bytes().splitlines()]
        rs=run(out,dest,inputs)
        m=json.loads(ev.checked(ev.FOLIO/"manifest.json",ev.FOLIO_SHA))
        gold=[json.loads(l) for l in ev.checked(ev.FOLIO/"dev-sentences.jsonl",m["partitions"]["dev-sentences"]["sha256"]).splitlines()]
        old=json.loads((ROOT/"target/round83/native-shape/results.json").read_bytes())["observations"]
        assert len(gold)==len(inputs)==len(old)
        obs=[]
        for g,i,r,b in zip(gold,inputs,rs,old,strict=True):
            assert g["text"]==i["text"] and g["id"]==b["id"]
            try:shape,_=abstract(g["ast"])
            except (ValueError,KeyError):shape=None
            ps=[p["program"] for p in r.get("candidates",[])]
            obs.append(dict(id=g["id"],supported=shape is not None,top=bool(ps and ps[0]==shape),oracle=shape in ps,prior_oracle=b["factored"]["oracle"],unique_shapes=len({tuple(p) for p in ps}),error=r.get("error")))
        metrics={k:sum(o[k] for o in obs) for k in ("supported","top","oracle","unique_shapes")}
        metrics.update(rows=len(obs),recovered=sum(o["oracle"] and not o["prior_oracle"] for o in obs),regressed=sum(o["prior_oracle"] and not o["oracle"] for o in obs))
    else:
        prior=ROOT/"target/round83/native-folio" if a.mode=="folio" else ROOT/f"target/round82/native-{a.mode}"
        inputs=[json.loads(l) for l in (prior/"inputs.jsonl").read_bytes().splitlines()]
        rs=run(out,dest,inputs)
        old=json.loads((prior/"results.json").read_bytes())["observations"]
        assert len(old)==len(rs)
        obs=[]
        for r,b in zip(rs,old,strict=True):
            st=ev.state(r)
            obs.append(dict(id=b["id"],gold=b["gold"],state=st,correct=st==b["gold"],prior_correct=b["correct"],error=r.get("error")))
        metrics=ev.summarize(obs)
        metrics.update(recovered=sum(o["correct"] and not o["prior_correct"] for o in obs),regressed=sum(o["prior_correct"] and not o["correct"] for o in obs),errors=dict(collections.Counter(o["error"] for o in obs if o["error"])))
    ev.ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,promotion_eligible=False,semantic_verified=False))
    print(a.mode,metrics,flush=True)
if __name__=="__main__":main()
