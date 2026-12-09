#!/usr/bin/env python3
"""Native complete-formula verification: parity, development, primary, transfer.

All candidate generation and verification is Rust; labels are used only after
outputs are frozen. Previously exposed development sets are not sealed tests.
"""
import argparse,collections,json,subprocess
from pathlib import Path
import v9_9_3_eval_native_program_round74 as ev
from v9_9_3_eval_proposition_programs_round60 import DIR as FOLIO,MANIFEST as FOLIO_SHA,GOLD,summarize,checked
ROOT=ev.ROOT
OUT=ROOT/"target/round82"
LOGIC=ROOT/"target/round76"
LINKER=ROOT/"target/round78"
def run(dest,inputs):
    ev.write_lines(dest/"inputs.jsonl",inputs)
    f=json.loads((OUT/"freeze.json").read_bytes());l=json.loads((LINKER/"freeze.json").read_bytes())
    args=[str(OUT/"native-verified-logic.exe"),str(ev.GRAPH),ev.GRAPH_SHA,str(LOGIC/"logic.json"),f["logic_sha256"],str(LINKER/"linker.json"),l["export_sha256"],str(OUT/"verifier.json"),f["export_sha256"]]
    with (dest/"inputs.jsonl").open("rb") as src,(dest/"outputs.jsonl").open("xb") as out,(dest/"stderr.txt").open("xb") as err:
        subprocess.run(args,stdin=src,stdout=out,stderr=err,check=True)
    rs=[json.loads(l) for l in (dest/"outputs.jsonl").read_bytes().splitlines()]
    assert len(rs)==len(inputs) and all(r["semantic_verified"] is False and r["action_authorized"] is False for r in rs)
    ev.write_json(dest/"prediction-freeze.json",dict(outputs_sha256=ev.sha((dest/"outputs.jsonl").read_bytes()),gold_sent_to_executable=False))
    return rs
def state(v):
    rep=v.get("conditional_replay")
    if not rep:return "missing_program"
    if rep["consensus_option"] is not None:return ("true","false")[rep["consensus_option"]]
    if all(h["alternatives"][0]["state"]=="unknown" for h in rep["hypotheses"]):return "unknown"
    return rep["consensus_status"]
def main():
    p=argparse.ArgumentParser();p.add_argument("--mode",choices=("parity","folio","main","contract","science"),required=True);a=p.parse_args()
    f=json.loads((OUT/"freeze.json").read_bytes());l=json.loads((LINKER/"freeze.json").read_bytes())
    assert f["train_only"] is True and f["logic_sha256"]==l["logic_sha256"]
    checked(LOGIC/"logic.json",f["logic_sha256"]);checked(LINKER/"linker.json",l["export_sha256"]);checked(OUT/"verifier.json",f["export_sha256"]);checked(ev.GRAPH,ev.GRAPH_SHA)
    dest=OUT/("native-"+a.mode);dest.mkdir(exist_ok=False)
    ev.write_json(dest/"freeze.json",dict(development_only=True,promotion_eligible=False,mode=a.mode,binary_sha256=ev.sha((OUT/"native-verified-logic.exe").read_bytes()),logic_sha256=f["logic_sha256"],linker_sha256=l["export_sha256"],verifier_sha256=f["export_sha256"],graph_sha256=ev.GRAPH_SHA,source_sha256=ev.sha(Path(__file__).read_bytes())))
    if a.mode=="main":
        # The base scorer writes its own freeze record, so keep the local
        # runner's output freeze under a distinct name for this mode.
        def main_run(d,inputs):
            result=run(d,inputs)
            (d/"prediction-freeze.json").rename(d/"native-prediction-freeze.json")
            return result
        ev.run=main_run;ev.evaluate_main(dest);return
    if a.mode=="parity":
        import torch
        from v9_9_3_train_logic_verifier_round82 import TreeVerifier,FEATURE_SHA
        torch.set_num_threads(4);checked(LOGIC/"train-features.pt",FEATURE_SHA);checked(OUT/"weights.pt",f["weights_sha256"])
        rows=torch.load(LOGIC/"train-features.pt",weights_only=True,map_location="cpu")
        ordered=sorted(rows,key=lambda e:ev.sha(("logic-parity:"+e["row"]["id"]).encode()))[:48]
        rs=run(dest,[dict(kind="raw",text=e["row"]["text"]) for e in ordered])
        model=TreeVerifier();model.load_state_dict(torch.load(OUT/"weights.pt",weights_only=True,map_location="cpu"));model.eval()
        obs=[]
        with torch.no_grad():
            for e,r in zip(ordered,rs,strict=True):
                enc=model.encode(e);errors=[];bad=0
                for p in r.get("candidates",[]):
                    try:bind={k:e["pool"].index(tuple(v["token_range"])) for k,v in p["bindings"].items()}
                    except ValueError:bad+=1;continue
                    expected=float(model.score(enc,p["program"],bind));errors.append(abs(expected-p["score"]))
                obs.append(dict(id=e["row"]["id"],compared=len(errors),missing_span=bad,max_error=max(errors) if errors else None,error=r.get("error")))
        metrics=dict(rows=len(obs),compared=sum(o["compared"] for o in obs),missing_span=sum(o["missing_span"] for o in obs),max_score_error=max((o["max_error"] for o in obs if o["max_error"] is not None),default=None))
        ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,train_only=True));print(a.mode,metrics,flush=True);return
    if a.mode=="folio":
        m=json.loads(checked(FOLIO/"manifest.json",FOLIO_SHA))
        def rows(name):return [json.loads(l) for l in checked(FOLIO/f"{name}.jsonl",m["partitions"][name]["sha256"]).splitlines()]
        sentences={r["id"]:r for r in rows("dev-sentences")};cases=rows("dev-cases")
        inputs=[dict(kind="decisions",question_id="q",request=dict(profile="balanced",reference_time="2026-01-01T00:00:00Z",evidence=[dict(id=f"e{i}",excerpt=sentences[k]["text"],trust_tier="verified_internal") for i,k in enumerate(c["premises"])],questions={"q":dict(type="noul",proposition=sentences[c["claim"]]["text"])})) for c in cases]
        rs=run(dest,inputs)
        prior=json.loads((ROOT/"target/round81/native-linked-folio/results.json").read_bytes())["observations"]
        gold=[dict(id=c["id"],gold=GOLD[c["gold"]],story=c["story"]) for c in cases]
    else:
        source=ROOT/"target/round71"/a.mode
        frames=[json.loads(l) for l in (source/"requests.jsonl").read_bytes().splitlines()]
        rs=run(dest,[dict(kind="decisions",request=r["request"],question_id=r["question_id"]) for r in frames])
        prior=json.loads((source/"results.json").read_bytes())["observations"]
        assert [r["id"] for r in frames]==[r["id"] for r in prior]
        gold=[dict(id=r["id"],gold=r["gold"]) for r in prior]
    assert [r["id"] for r in gold]==[r["id"] for r in prior]
    obs=[]
    for g,r,b in zip(gold,rs,prior,strict=True):
        st=state(r);obs.append(dict(**g,state=st,correct=st==g["gold"],prior_correct=b["correct"],error=r.get("error"),complete_hypotheses=len(r.get("complete_hypotheses",[]))))
    metrics=summarize(obs);metrics.update(recovered=sum(r["correct"] and not r["prior_correct"] for r in obs),regressed=sum(r["prior_correct"] and not r["correct"] for r in obs),errors=dict(collections.Counter(r["error"] for r in obs if r["error"])))
    ev.write_json(dest/"results.json",dict(metrics=metrics,observations=obs,semantic_verified=False,promotion_eligible=False));print(a.mode,metrics,flush=True)
if __name__=="__main__":main()
