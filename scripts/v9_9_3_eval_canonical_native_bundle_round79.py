#!/usr/bin/env python3
"""Hash-bound native composition bundle and canonical Decisions retention.

Run every frozen primary scenario with and without the bundle on one binary.
Only the diagnostic payload may change. Never use it to choose the answer.
"""
import collections,json,shutil,subprocess,time
from pathlib import Path
from v9_9_3_eval_native_program_round74 import ROOT,sha,checked,write_json,write_lines
from v9_9_3_eval_decisions_research import research_binding
from v9_9_3_score_canonical_compiler_round70b import BASELINES,matches
OUT=ROOT/"target/round79"
EXE=OUT/"alr-native-composition.exe"
EXE_SHA="0b8c6cb8a4e927331fd53e9b1c2b143616d756c9b3419c8c39fcbaa42c376246"
MODEL=ROOT/"models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1"
MODEL_SHA="5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"
ARTIFACTS={
    "graph":("target/round73/graph.json","996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29"),
    "numeric":("target/round77/evidence-rank/verifier.json","8fe4515ec2043a4db849e030d293bd0939f3f9f7ec99e97c44b84aefc43561a3"),
    "logic":("target/round76/logic.json","af80a8c5d1e56d2ed7db8fcf08825494fe3df09432f83e429c52fbeb6d4f40f3"),
    "linker":("target/round78/linker.json","200482d563883580dda90ad8636962e3b1d9a372ca3eeced2879fe54fde530c8")}
def bundle():
    d=OUT/"bundle";d.mkdir(exist_ok=False)
    items={}
    for k,(path,h) in ARTIFACTS.items():
        raw=checked(ROOT/path,h);p=d/(k+".json");p.write_bytes(raw)
        items[k]=dict(path=p.name,sha256=h)
    p=d/"bundle.json";write_json(p,dict(schema="ALR-NATIVE-COMPOSITION-1",baseline_sha256=MODEL_SHA,**items))
    return p,sha(p.read_bytes())
def stable(x):
    # Canonical answer content and full evidence/citation proofs. Only
    # nondeterministic transport/measurement fields are omitted.
    if isinstance(x,dict):
        return {k:stable(v) for k,v in x.items() if k not in ("latency_ms","elapsed_ms","duration_ms","total_latency_ms","processing_time_ms","execution_time_ms","request_id","inference_ms")}
    if isinstance(x,list):return [stable(v) for v in x]
    return x
def invoke(p,extra):
    cmd=[str(EXE),"decisions","--input",str(p),"--research-artifact",str(MODEL)]+extra
    start=time.perf_counter()
    proc=subprocess.run(cmd,cwd=ROOT,capture_output=True,timeout=240,check=True)
    return json.loads(proc.stdout),time.perf_counter()-start
def main():
    checked(EXE,EXE_SHA);checked(MODEL,MODEL_SHA)
    b,h=bundle();p=OUT/"canonical";p.mkdir(exist_ok=False)
    frames=[json.loads(l) for l in (ROOT/"target/round70b/requests.jsonl").read_bytes().splitlines()]
    scenarios={}
    for f in frames:
        assert f["scenario"] not in scenarios or scenarios[f["scenario"]]==f["request"]
        scenarios[f["scenario"]]=f["request"]
    write_json(p/"freeze.json",dict(binary_sha256=EXE_SHA,model_sha256=MODEL_SHA,bundle_sha256=h,request_sha256=sha((ROOT/"target/round70b/requests.jsonl").read_bytes()),source_sha256=sha(Path(__file__).read_bytes()),scenarios=len(scenarios),questions=len(frames),promotion_eligible=False))
    req_dir=p/"requests";req_dir.mkdir()
    by={};diffs=[]
    with (p/"outputs.jsonl").open("x",encoding="utf8") as out:
        for i,(sid,req) in enumerate(scenarios.items()):
            rp=req_dir/f"{i:04}.json";write_json(rp,req)
            a,ta=invoke(rp,[])
            c,tc=invoke(rp,["--native-research-bundle",str(b),"--expected-native-bundle-sha256",h])
            for r in (a,c):
                ok,why=research_binding(r,MODEL_SHA,req["questions"]);assert ok,why
            d=c["native_composition"]
            assert d["bundle_sha256"]==h and d["production_override"] is False and d["action_authorized"] is False and d["semantic_verified"] is False
            assert set(d["reports"])==set(req["questions"])
            for qid in req["questions"]:
                report=d["reports"][qid]
                assert report["action_authorized"] is False and report["semantic_verified"] is False
                same=stable(a["answers"][qid])==stable(c["answers"][qid])
                if not same:diffs.append(dict(scenario=sid,question=qid,before=a["answers"][qid],after=c["answers"][qid]))
                by[sid+"/"+qid]=dict(unchanged=same,diagnostic=report)
            out.write(json.dumps(dict(scenario=sid,baseline=a,combined=c,baseline_seconds=ta,combined_seconds=tc),ensure_ascii=False,sort_keys=True)+"\n");out.flush()
            if i%5==0:print("canonical",i+1,len(scenarios),"differences",len(diffs),flush=True)
    write_json(p/"differences.json",diffs)
    write_json(p/"prediction-freeze.json",dict(output_sha256=sha((p/"outputs.jsonl").read_bytes()),gold_read_before_predictions=False))
    controls={k:json.loads(checked(ROOT/path,d))["partitions"]["regression"]["observations"]["D01"] for k,(path,d) in BASELINES.items()}
    controls["50f"]=json.loads(checked(ROOT/"target/round50/main-50f.json","3b8d00c477d962009761a247a29d1afd21bc617de1d066c242ee599f0bff0614"))["partitions"]["regression"]["observations"]["D01"]
    control={k:{r["scenario_id"]+"/"+r["question_id"]:r for r in v} for k,v in controls.items()}
    metrics=collections.Counter();obs=[]
    for f in frames:
        v=by[f["id"]];gold=control["56a"][f["id"]]["gold_answer"];r=v["diagnostic"]
        o=dict(id=f["id"],kind=f["kind"],unchanged=v["unchanged"],conditional={},prior_correct=control["56a"][f["id"]]["correct"])
        metrics.update(rows=1,unchanged=v["unchanged"])
        for kind in ("numeric","logic"):
            report=r[kind];replay=report.get("conditional_replay");inv=report.get("inventory",{})
            option=replay["consensus_option"] if replay else None
            value=None if option is None else option==0 if f["kind"]=="noul" else inv["choice_labels"][option] if f["kind"]=="choice" else inv["score_anchors"][option]
            correct=matches(value,gold)
            metrics.update({kind+"_decisive":value is not None,kind+"_conditional_correct":correct,kind+"_new_conditional_correct":correct and not o["prior_correct"],kind+"_incorrect_override":value is not None and not correct})
            o["conditional"][kind]=dict(value=value,correct=correct,status=report.get("status"),semantic_verified=False)
        obs.append(o)
    write_json(p/"results.json",dict(metrics=dict(metrics),observations=obs,production_override=False,promotion_eligible=False,independently_verified_new=0))
    print("canonical",dict(metrics),flush=True)
    assert not diffs,"canonical answer content changed"
if __name__=="__main__":main()
