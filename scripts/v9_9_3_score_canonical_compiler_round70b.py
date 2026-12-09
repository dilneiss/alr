#!/usr/bin/env python3
"""Score frozen primary predictions only; no fitting, calibration or repair."""
import argparse,collections,json
from pathlib import Path
from v9_9_3_eval_proposition_programs_round60 import ROOT,sha,checked
OUT=ROOT/"target/round70b"
BASELINES={"56a":("target/round56/main-56a.json","057c36e1242407970de46ecb143af2270f60ad0cdecef399174fc862a66238c3"),"47b":("target/round47/main-47b.json","54289f0b4acfe0152bdd693940347f5c66964ddca6985a33a34aa5508326dfdc"),"378bcea":("target/round59/main-exact-378bcea.json","b9a9f02578061878210860b5c2cafe98656d85fa807f04ec20bc5415fd133236")}
def answer(row):
    raw=row.get("raw",{});idx=raw.get("consensus_option");inv=row["inventory"]
    if idx is not None:
        if row["kind"]=="noul":return idx==0
        if row["kind"]=="choice":return inv["choice_labels"][idx]
        return inv["score_anchors"][idx]
    if row["kind"]=="noul" and raw.get("hypotheses") and all(h["alternatives"][0]["state"]=="unknown" for h in raw["hypotheses"]):return "UNKNOWN"
    return None
def matches(a,b):
    if isinstance(b,bool):return a is b
    if isinstance(b,(int,float)):return isinstance(a,(int,float)) and not isinstance(a,bool) and abs(a-b)<1e-9
    return a is not None and a==b
def grounding(row):
    # Validate original evidence and window byte identities for every logical
    # binding and numeric operand actually emitted. This is provenance only.
    inv=row["inventory"];raw=row.get("raw",{});count=0
    if not raw.get("hypotheses"):return 0
    sources={x["evidence_id"]:x for x in inv["sources"]}
    for h in raw["hypotheses"]:
        windows={}
        for w in h["window_origins"]:
            r=sources[w["evidence_id"]];b=r["excerpt"].encode()
            assert sha(b)==r["sha256"]==w["evidence_sha256"]
            a,z=w["utf8_range"];assert 0<=a<z<=len(b)
            t=b[a:z];t.decode();assert sha(t)==w["window_sha256"]
            windows[w["window_id"]]=t
        def walk(x,alt):
            nonlocal count
            t=x["trace"];k=t["kind"]
            if k in ("composite","independent_records"):
                for y in t["children"]:walk(y,alt)
            elif k=="logic":
                proof=t["proof"];claim=alt["description"].encode()
                for traces in proof["traces"]+[proof["claim_traces"]]:
                    for trace in traces:
                        text=windows.get(trace["id"],claim)
                        assert trace["sha256"]==sha(text)
                        for b in trace["source_bindings"]:
                            a,z=b["utf8_range"];assert 0<=a<z<=len(text);text[a:z].decode();count+=1
            elif k in ("numeric","scope_limited"):
                proof=t["proof"];records=[s["excerpt"].encode() for s in inv["sources"]]+[alt["description"].encode()]
                assert len(records)==len(proof["record_digests"])
                assert all(sha(r)==d[1] for r,d in zip(records,proof["record_digests"],strict=True))
                for step in proof["steps"]:
                    for b in step["args"]:
                        if b["kind"]=="source":
                            text=records[b["record"]];a,z=b["start"],b["end"];assert 0<=a<z<=len(text);text[a:z].decode();count+=1
            else:raise ValueError(k)
        for x,a in zip(h["alternatives"],inv["alternatives"],strict=True):walk(x,a)
    return count
def main():
    p=argparse.ArgumentParser();p.add_argument("--expected",required=True);a=p.parse_args()
    raw=checked(OUT/"primary-predictions.jsonl",a.expected);pred=[json.loads(l) for l in raw.splitlines()]
    assert len(pred)==240
    controls={}
    for name,(rel,digest) in BASELINES.items():
        d=json.loads(checked(ROOT/rel,digest))
        controls[name]={r["scenario_id"]+"/"+r["question_id"]:r for r in d["partitions"]["regression"]["observations"]["D01"]}
    # 50f identity is stored in its immutable prior snapshot; resolve the
    # exact artifact hash there rather than invent a digest.
    m=json.loads((ROOT/"target/round50/source-50f/manifest.json").read_bytes())
    path="target/round50/main-50f.json";digest=m["artifacts"][path]["sha256"]
    controls["50f"]={r["scenario_id"]+"/"+r["question_id"]:r for r in json.loads(checked(ROOT/path,digest))["partitions"]["regression"]["observations"]["D01"]}
    assert all(set(c)=={r["id"] for r in pred} for c in controls.values())
    obs=[];metrics=collections.defaultdict(collections.Counter)
    for r in pred:
        base=controls["56a"][r["id"]];gold=base["gold_answer"];value=answer(r);correct=matches(value,gold)
        decisive=value is not None and value!="UNKNOWN"
        assert r.get("raw",{}).get("semantic_verified",False) is False
        assert r.get("raw",{}).get("action_authorized",False) is False
        g=grounding(r)
        row=dict(id=r["id"],kind=r["kind"],gold=gold,conditional_answer=value,correct=correct,decisive=decisive,status=r["status"],grounded_bindings=g,
            native_agreement=r.get("raw",{}).get("native_agreement",False),controls={k:v[r["id"]]["correct"] for k,v in controls.items()})
        obs.append(row)
        for key in ("all",r["kind"]):
            c=metrics[key];c["rows"]+=1;c["correct"]+=correct;c["decisive"]+=decisive;c["decisive_correct"]+=decisive and correct;c["grounded_bindings"]+=g
            c["native_agreement"]+=row["native_agreement"];c["new_conditional_correct"]+=decisive and correct and not base["correct"]
            c["counterfactual_override_loss"]+=decisive and not correct and base["correct"]
            c["unknown_overridden"]+=decisive and gold=="UNKNOWN"
            c["independently_verified_new_proofs"]+=0
    report=dict(development_only=True,promotion_eligible=False,primary_prediction_sha256=a.expected,metrics={k:dict(v) for k,v in metrics.items()},observations=obs,conditional_only=True,production_override=False)
    dest=OUT/"primary-scored.json"
    with dest.open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print(report["metrics"],sha(dest.read_bytes()),flush=True)
if __name__=="__main__":main()
