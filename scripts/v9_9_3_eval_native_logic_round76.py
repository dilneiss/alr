#!/usr/bin/env python3
"""Frozen native proposition beam evaluation: no labels enter executable inputs."""
import argparse,collections,json,subprocess
from pathlib import Path
import v9_9_3_eval_native_program_round74 as ev
from v9_9_3_eval_proposition_programs_round60 import DIR,MANIFEST,GOLD,summarize,checked
from v9_9_3_train_proposition_compiler_round59 import abstract

OUT=ev.ROOT/"target/round76"
def main():
    p=argparse.ArgumentParser();p.add_argument("--mode",choices=("main","folio","parity"),required=True);a=p.parse_args()
    f=json.loads((OUT/"freeze.json").read_bytes())
    assert f["official_validation_read"] is False
    ev.OUT=OUT;ev.EXE=OUT/"native-logic.exe";ev.WEIGHT=OUT/"logic.json";ev.WEIGHT_SHA=f["artifact_sha256"]
    checked(ev.WEIGHT,ev.WEIGHT_SHA);checked(ev.GRAPH,ev.GRAPH_SHA)
    dest=OUT/("native-"+a.mode);dest.mkdir(exist_ok=False)
    ev.write_json(dest/"freeze.json",dict(development_only=True,promotion_eligible=False,mode=a.mode,binary_sha256=ev.sha(ev.EXE.read_bytes()),logic_sha256=ev.WEIGHT_SHA,graph_sha256=ev.GRAPH_SHA,manifest_sha256=MANIFEST,source_sha256=ev.sha(Path(__file__).read_bytes())))
    if a.mode=="main":
        ev.evaluate_main(dest);return
    m=json.loads(checked(DIR/"manifest.json",MANIFEST))
    def rows(name):return [json.loads(l) for l in checked(DIR/f"{name}.jsonl",m["partitions"][name]["sha256"]).splitlines()]
    sentences={r["id"]:r for r in rows("dev-sentences")}
    if a.mode=="parity":
        ordered=list(sentences.values());raw=ev.run(dest,[dict(kind="raw",text=r["text"]) for r in ordered])
        ref=json.loads((OUT/"dev-proposals.json").read_bytes())
        obs=[]
        for r,v in zip(ordered,raw,strict=True):
            c=v.get("candidates",[]);b=ref.get(r["id"],[])
            cp=[x["executable"] for x in c];bp=[x["executable"] for x in b]
            exact=cp==bp
            gold=None
            try:gold=abstract(r["ast"])[0]
            except (ValueError,KeyError):pass
            obs.append(dict(id=r["id"],exact_beam=exact,exact_top=cp[:1]==bp[:1],shape_correct=bool(c and c[0]["program"]==gold),shape_oracle=any(x["program"]==gold for x in c),native=cp,python=bp))
        metrics={k:sum(x[k] for x in obs) for k in ("exact_beam","exact_top","shape_correct","shape_oracle")};metrics["rows"]=len(obs)
        ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs));print(metrics,flush=True);return
    cases=rows("dev-cases")
    reqs=[dict(kind="decisions",question_id="q",request=dict(profile="balanced",reference_time="2026-01-01T00:00:00Z",evidence=[dict(id=f"e{i}",excerpt=sentences[k]["text"],trust_tier="verified_internal") for i,k in enumerate(c["premises"])],questions={"q":dict(type="noul",proposition=sentences[c["claim"]]["text"])})) for c in cases]
    rs=ev.run(dest,reqs)
    ev.write_json(dest/"prediction-freeze.json",dict(outputs_sha256=ev.sha((dest/"outputs.jsonl").read_bytes()),gold_sent_to_executable=False))
    obs=[]
    for c,v in zip(cases,rs,strict=True):
        rep=v.get("conditional_replay");state="missing_program"
        if rep:
            if rep["consensus_option"] is not None:state=("true","false")[rep["consensus_option"]]
            elif all(h["alternatives"][0]["state"]=="unknown" for h in rep["hypotheses"]):state="unknown"
            else:state=rep["consensus_status"]
        gold=GOLD[c["gold"]]
        obs.append(dict(id=c["id"],story=c["story"],state=state,gold=gold,correct=state==gold,error=v.get("error"),complete_hypotheses=len(v.get("complete_hypotheses",[]))))
    metrics=summarize(obs)
    ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,semantic_verified=False,promotion_eligible=False));print(metrics,flush=True)
if __name__=="__main__":main()
