#!/usr/bin/env python3
"""Frozen native CPU program inference + paired development evaluation.

The native executable receives raw texts, or only the existing R72 hypotheses
in the explicitly separate reranking ablation. It never receives answers,
human programs or gold support. No official test/validation is opened.
"""
import argparse,collections,hashlib,json,subprocess
from pathlib import Path
from v9_9_3_train_numeric_compiler_round65 import ROOT,DIR,MANIFEST,checked,read,raw_eligible
from v9_9_3_train_joint_numeric_program_round66 import score_result,support
OUT=ROOT/"target/round74"
EXE=OUT/"native-program.exe"
GRAPH=ROOT/"target/round73/graph.json"
WEIGHT=OUT/"verifier.json"
GRAPH_SHA="996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29"
WEIGHT_SHA="9020c67fc4e8ae68dd3fdfbc12d38f655e96488cee99a274aca7e4d393c1dc02"
R72_SHA="d05ac9b23c58b0f14309bae099ff48638c6d34a7b50d3046012cd8b08d6263d6"
R66_SHA="f006fc9fc024a5e0ba8e3851b9feeb005d0213422eac007e8c4390cbfde6df88"
def sha(b):return hashlib.sha256(b).hexdigest()
def write_json(path,value):
    with path.open("x",encoding="utf8") as f:json.dump(value,f,sort_keys=True,ensure_ascii=False,allow_nan=False)
def write_lines(path,rows):
    with path.open("xb") as f:
        for r in rows:f.write(json.dumps(r,ensure_ascii=False,sort_keys=True).encode()+b"\n")
def run(dest,inputs):
    write_lines(dest/"inputs.jsonl",inputs)
    with (dest/"inputs.jsonl").open("rb") as src,(dest/"outputs.jsonl").open("xb") as out,(dest/"stderr.txt").open("xb") as err:
        p=subprocess.run([str(EXE),str(GRAPH),GRAPH_SHA,str(WEIGHT),WEIGHT_SHA],stdin=src,stdout=out,stderr=err,check=False)
    assert p.returncode==0,p.returncode
    rs=[json.loads(l) for l in (dest/"outputs.jsonl").read_bytes().splitlines()]
    assert len(rs)==len(inputs)
    assert all(r["semantic_verified"] is False and r["action_authorized"] is False for r in rs)
    return rs
def prior(path,digest):
    return json.loads(checked(ROOT/path,digest))["observations"]
def evaluate_numeric(mode,dest):
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    rows=read(DIR/"dev-text.jsonl",manifest["partitions"]["dev"]["sha256"])
    r72=prior("target/round72/cross-pointer/results.json",R72_SHA)
    r66=prior("target/round66/joint-program/results.json",R66_SHA)
    assert [r["id"] for r in rows]==[r["id"] for r in r72]==[r["id"] for r in r66]
    inputs=[]
    for r,o in zip(rows,r72,strict=True):
        p=[p["proposal"]["program"] for p in o["proposals"]] if mode=="rank" else []
        # Empty frozen beam is represented as a skipped input, not a new
        # generation request (which would contaminate the rank-only ablation).
        inputs.append(dict(kind="raw",records=r["records"],question=r["question"],programs=p))
    if mode=="rank":
        positions=[i for i,r in enumerate(inputs) if r["programs"]]
        results=run(dest,[inputs[i] for i in positions])
        rs=[dict(status="no_frozen_beam",candidates=[]) for _ in rows]
        for i,v in zip(positions,results,strict=True):rs[i]=v
    else:rs=run(dest,inputs)
    obs=[]
    for r,v,b,c in zip(rows,rs,r72,r66,strict=True):
        candidates=v.get("candidates",[])
        first=candidates[0] if candidates else None
        correct=bool(first and score_result(first["replay"],r["gold_answer"]))
        grounded=bool(correct and support(r,first["replay"])[1])
        strict=bool(first and len(first["replay"]["used_steps"])==len(first["proposal"]["program"]) and first["replay"]["final_source_spans"])
        obs.append(dict(id=r["id"],correct=correct,correct_with_gold_support=grounded,executed=first is not None,strict_dependency=bool(strict),oracle=any(score_result(x["replay"],r["gold_answer"]) for x in candidates),prior72_correct=b["correct"],prior66_correct=c["correct"],status=v.get("status"),error=v.get("error"),selected=first))
    metrics={k:sum(o[k] for o in obs) for k in ("correct","correct_with_gold_support","executed","strict_dependency","oracle")}
    metrics.update(rows=len(obs),recovered_vs72=sum(o["correct"] and not o["prior72_correct"] for o in obs),regressed_vs72=sum(not o["correct"] and o["prior72_correct"] for o in obs),recovered_vs66=sum(o["correct"] and not o["prior66_correct"] for o in obs),regressed_vs66=sum(not o["correct"] and o["prior66_correct"] for o in obs))
    write_json(dest/"results.json",dict(development_only=True,promotion_eligible=False,mode=mode,metrics=metrics,observations=obs))
    print(mode,metrics,flush=True)
def evaluate_main(dest):
    p=ROOT/"target/round70b/requests.jsonl"
    frames=[json.loads(l) for l in p.read_bytes().splitlines()]
    assert len(frames)==240
    rs=run(dest,[dict(kind="decisions",request=r["request"],question_id=r["question_id"]) for r in frames])
    # Freeze outputs before reading the previous D01/gold.
    write_json(dest/"prediction-freeze.json",dict(rows=len(rs),request_sha256=sha(p.read_bytes()),outputs_sha256=sha((dest/"outputs.jsonl").read_bytes()),primary_gold_read=False))
    from v9_9_3_score_canonical_compiler_round70b import BASELINES,matches
    controls={k:json.loads(checked(ROOT/p,d))["partitions"]["regression"]["observations"]["D01"] for k,(p,d) in BASELINES.items()}
    controls["50f"]=json.loads(checked(ROOT/"target/round50/main-50f.json","3b8d00c477d962009761a247a29d1afd21bc617de1d066c242ee599f0bff0614"))["partitions"]["regression"]["observations"]["D01"]
    controls={k:{r["scenario_id"]+"/"+r["question_id"]:r for r in v} for k,v in controls.items()}
    assert all(set(c)=={r["id"] for r in frames} for c in controls.values())
    metrics=collections.defaultdict(collections.Counter);obs=[]
    for f,v in zip(frames,rs,strict=True):
        base=controls["56a"][f["id"]];gold=base["gold_answer"];value=None
        replay=v.get("conditional_replay");inv=v.get("inventory",{})
        if replay and replay["consensus_option"] is not None:
            i=replay["consensus_option"]
            value=i==0 if f["kind"]=="noul" else inv["choice_labels"][i] if f["kind"]=="choice" else inv["score_anchors"][i]
        correct=matches(value,gold);decisive=value is not None
        obs.append(dict(id=f["id"],kind=f["kind"],gold=gold,conditional_answer=value,correct=correct,decisive=decisive,native_agreement=bool(replay and replay["native_agreement"]),status=v.get("status","replayed" if replay else "missing_complete_program"),controls={k:c[f["id"]]["correct"] for k,c in controls.items()}))
        for kind in ("all",f["kind"]):
            m=metrics[kind];m["rows"]+=1;m["conditional_correct"]+=correct;m["conditional_decisive"]+=decisive;m["new_conditional_correct"]+=correct and not base["correct"];m["counterfactual_loss"]+=decisive and not correct and base["correct"];m["unknown_override"]+=decisive and gold=="UNKNOWN";m["native_agreement"]+=bool(replay and replay["native_agreement"]);m["independently_verified_new"]+=0
    m={k:dict(v) for k,v in metrics.items()}
    write_json(dest/"results.json",dict(development_only=True,promotion_eligible=False,semantic_verified=False,metrics=m,observations=obs))
    print("main",m,flush=True)
def main():
    p=argparse.ArgumentParser();p.add_argument("--mode",choices=("raw","rank","main"),required=True);a=p.parse_args()
    checked(GRAPH,GRAPH_SHA);checked(WEIGHT,WEIGHT_SHA)
    dest=OUT/("native-"+a.mode);dest.mkdir(parents=True,exist_ok=False)
    write_json(dest/"freeze.json",dict(development_only=True,promotion_eligible=False,mode=a.mode,binary_sha256=sha(EXE.read_bytes()),graph_sha256=GRAPH_SHA,weights_sha256=WEIGHT_SHA,source_sha256=sha(Path(__file__).read_bytes()),finqa_manifest_sha256=MANIFEST,round72_sha256=R72_SHA,external_read=False))
    if a.mode=="main":evaluate_main(dest)
    else:evaluate_numeric(a.mode,dest)
if __name__=="__main__":main()
