#!/usr/bin/env python3
"""Evaluate frozen R77 and R78 without refitting or changing primary decisions."""
import argparse,json,subprocess
import v9_9_3_eval_native_program_round74 as ev
from v9_9_3_eval_proposition_programs_round60 import DIR as FOLIO,MANIFEST as FOLIO_SHA,GOLD,summarize,checked
ROOT=ev.ROOT
R77=ROOT/"target/round77"
R78=ROOT/"target/round78"
LOGIC=ROOT/"target/round76"
def main():
    p=argparse.ArgumentParser();p.add_argument("--mode",choices=["raw","rank","main","tables","linked-folio","linked-main"],required=True);a=p.parse_args()
    mode=a.mode
    if mode.startswith("linked"):
        f=json.loads((R78/"freeze.json").read_bytes());g=json.loads((LOGIC/"freeze.json").read_bytes())
        ev.EXE=R78/"native-linked-logic.exe";ev.WEIGHT=LOGIC/"logic.json";ev.WEIGHT_SHA=g["artifact_sha256"]
        linker=R78/"linker.json";linker_sha=f["export_sha256"]
        checked(linker,linker_sha);checked(ev.WEIGHT,ev.WEIGHT_SHA);checked(ev.GRAPH,ev.GRAPH_SHA)
        assert f["logic_sha256"]==ev.WEIGHT_SHA
        dest=R78/("native-"+mode);dest.mkdir(exist_ok=False)
        def run(dest,inputs):
            ev.write_lines(dest/"inputs.jsonl",inputs)
            with (dest/"inputs.jsonl").open("rb") as src,(dest/"outputs.jsonl").open("xb") as out,(dest/"stderr.txt").open("xb") as err:
                subprocess.run([str(ev.EXE),str(ev.GRAPH),ev.GRAPH_SHA,str(ev.WEIGHT),ev.WEIGHT_SHA,str(linker),linker_sha],stdin=src,stdout=out,stderr=err,check=True)
            rows=[json.loads(l) for l in (dest/"outputs.jsonl").read_bytes().splitlines()]
            assert len(rows)==len(inputs) and all(r["semantic_verified"] is False and r["action_authorized"] is False for r in rows)
            return rows
        ev.run=run
        ev.write_json(dest/"freeze.json",dict(development_only=True,promotion_eligible=False,mode=mode,binary_sha256=ev.sha(ev.EXE.read_bytes()),logic_sha256=ev.WEIGHT_SHA,linker_sha256=linker_sha,graph_sha256=ev.GRAPH_SHA,source_sha256=ev.sha(__import__("pathlib").Path(__file__).read_bytes())))
        if mode=="linked-main":ev.evaluate_main(dest);return
        m=json.loads(checked(FOLIO/"manifest.json",FOLIO_SHA))
        def rows(name):return [json.loads(l) for l in checked(FOLIO/f"{name}.jsonl",m["partitions"][name]["sha256"]).splitlines()]
        sentences={r["id"]:r for r in rows("dev-sentences")};cases=rows("dev-cases")
        requests=[dict(kind="decisions",question_id="q",request=dict(profile="balanced",reference_time="2026-01-01T00:00:00Z",evidence=[dict(id=f"e{i}",excerpt=sentences[k]["text"],trust_tier="verified_internal") for i,k in enumerate(c["premises"])],questions={"q":dict(type="noul",proposition=sentences[c["claim"]]["text"])})) for c in cases]
        rs=run(dest,requests)
        ev.write_json(dest/"prediction-freeze.json",dict(outputs_sha256=ev.sha((dest/"outputs.jsonl").read_bytes()),gold_sent_to_executable=False))
        old=json.loads((LOGIC/"native-folio/results.json").read_bytes())["observations"]
        assert [r["id"] for r in old]==[r["id"] for r in cases]
        obs=[]
        for c,v,b in zip(cases,rs,old,strict=True):
            rep=v.get("conditional_replay");state="missing_program"
            if rep:
                if rep["consensus_option"] is not None:state=("true","false")[rep["consensus_option"]]
                elif all(h["alternatives"][0]["state"]=="unknown" for h in rep["hypotheses"]):state="unknown"
                else:state=rep["consensus_status"]
            gold=GOLD[c["gold"]]
            obs.append(dict(id=c["id"],story=c["story"],gold=gold,state=state,correct=state==gold,prior_correct=b["correct"],error=v.get("error"),complete_hypotheses=len(v.get("complete_hypotheses",[]))))
        metrics=summarize(obs);metrics.update(recovered=sum(r["correct"] and not r["prior_correct"] for r in obs),regressed=sum(r["prior_correct"] and not r["correct"] for r in obs))
        ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,semantic_verified=False,promotion_eligible=False));print(mode,metrics,flush=True);return
    f=json.loads((R77/"evidence-rank/freeze.json").read_bytes());assert f["train_only"] is True
    ev.OUT=R77;ev.EXE=R77/"native-program-v3.exe";ev.WEIGHT=R77/"evidence-rank/verifier.json";ev.WEIGHT_SHA=f["export_sha256"]
    checked(ev.WEIGHT,ev.WEIGHT_SHA);checked(ev.GRAPH,ev.GRAPH_SHA)
    dest=R77/("native-"+mode);dest.mkdir(exist_ok=False)
    ev.write_json(dest/"freeze.json",dict(mode=mode,development_only=True,promotion_eligible=False,binary_sha256=ev.sha(ev.EXE.read_bytes()),numeric_sha256=ev.WEIGHT_SHA,graph_sha256=ev.GRAPH_SHA,manifest_sha256=f["manifest_sha256"],source_sha256=ev.sha(__import__("pathlib").Path(__file__).read_bytes())))
    if mode=="main":ev.evaluate_main(dest)
    elif mode!="tables":ev.evaluate_numeric(mode,dest)
    else:
        data=R77/"finqa-expanded-v2";m=json.loads(checked(data/"manifest.json",f["manifest_sha256"]))
        rows=ev.read(data/"dev-tables.jsonl",m["partitions"]["dev-tables"]["sha256"])
        rs=ev.run(dest,[dict(kind="raw",question=r["question"],records=[{k:v for k,v in rec.items() if k in ("id","text","sha256")} for rec in r["records"]]) for r in rows])
        ev.write_json(dest/"prediction-freeze.json",dict(outputs_sha256=ev.sha((dest/"outputs.jsonl").read_bytes()),gold_sent_to_executable=False))
        obs=[]
        for r,v in zip(rows,rs,strict=True):
            candidates=v.get("candidates",[]);first=candidates[0] if candidates else None
            correct=bool(first and ev.score_result(first["replay"],r["gold_answer"]))
            obs.append(dict(id=r["id"],correct=correct,correct_with_gold_support=bool(correct and ev.support(r,first["replay"])[1]),executed=first is not None,oracle=any(ev.score_result(x["replay"],r["gold_answer"]) for x in candidates),error=v.get("error"),selected=first))
        metrics={k:sum(r[k] for r in obs) for k in ("correct","correct_with_gold_support","executed","oracle")};metrics["rows"]=len(obs)
        ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,development_only=True,promotion_eligible=False));print(mode,metrics,flush=True)
if __name__=="__main__":main()
