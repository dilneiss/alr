#!/usr/bin/env python3
"""Replay frozen 47b development inventories against a new experimental CLI.

Use byte-verified 47b observations instead of rerunning an unchanged binary.
No protected partition is opened and no candidate selection/training uses them.
"""
import argparse
import json
from pathlib import Path

from v9_9_3_eval_composition_round44 import evaluate
from v9_9_3_eval_decisions_research import sha256_file

ROOT=Path(__file__).resolve().parents[1]
MANIFEST_SHA="41d25df59621129a98b53d01d94f7904e375b2df5b3af7f0d6fdd583470e2439"
BASELINE_SHA="626c4f9e289cd53926c78b733a2b5248e1fd7720ee3738cece812dd394e11c02"
SUITES={
    "mixed":("target/round47/mixed-formula.json","target/round47/47a-47b-mixed.json"),
    "cardinality":("target/round47/cardinality.json","target/round47/47a-47b-cardinality.json"),
    "runtime":("target/round45/runtime.json","target/round47/45c-47b-runtime.json"),
    "multicriteria":("target/round45/multicriteria-45b-frozen.json","target/round47/45c-47b-multicriteria.json"),
    "composition":("target/round44/composition.json","target/round47/45c-47b-composition.json"),
    "policy":("target/round44/policy.json","target/round47/45c-47b-policy.json"),
}
INVENTORY_HASHES={
    "mixed":"d9f3dd67329a51ce8aa621f69921351fd4c0fc0d4cace89f8ba3f5b5161ce686",
    "cardinality":"29af1943e5acc99df35b9087738ac3c0d4b9af945d2bc309e89e9d87756e62ec",
    "runtime":"fb617772a542f2c9f722bcbb5bcdfc3eda3f9791a9cc3b7fb30e9b98675605d7",
    "multicriteria":"4007d9f9907f510f7f8af1b0270038239e7c08ca31ba4f30222282e848facf69",
    "composition":"f3f5c49eaac436864777cde6323587d903052d58320f14a430e8fa21b022479f",
    "policy":"8381be36503e1d2e6a60eebf09f03796035f76e6808cdf96fb376518c7cee162",
}


def checked(path,expected):
    if sha256_file(path)!=expected:raise ValueError("Identity mismatch: "+str(path.name))
    return json.loads(path.read_bytes())


def paired(before,after):
    if [r["id"] for r in before]!=[r["id"] for r in after]:raise ValueError("Inventory mismatch")
    detail=[]
    for b,a in zip(before,after,strict=True):
        lost_polarity=sorted(set(b["correct_polarity_ids"])-set(a["correct_polarity_ids"]))
        new_wrong=sorted(set(a["incorrect_polarity_ids"])-set(b["incorrect_polarity_ids"]))
        lost_decisive=sorted(set(b["decisive"])-set(a["decisive"]))
        row=dict(id=a["id"],regressed=b["correct"] and not a["correct"],
                 recovered=a["correct"] and not b["correct"],lost_polarity=lost_polarity,
                 new_wrong=new_wrong,lost_decisive=lost_decisive,
                 lost_proof=b["proof_correct"] and not a["proof_correct"],
                 lost_conflict=b["explicit_conflict"] and not a["explicit_conflict"],
                 new_false_conflict=a["explicit_conflict"] and not a["gold_conflict"] and not b["explicit_conflict"],
                 ungrounded=not a["grounded"],excluded=a["excluded"],authorized=a["action_authorized"])
        if any(v for k,v in row.items() if k!="id"):detail.append(row)
    return dict(n=len(after),before=sum(r["correct"] for r in before),after=sum(r["correct"] for r in after),
        regressed=sum(r["regressed"] for r in detail),recovered=sum(r["recovered"] for r in detail),
        lost_polarity=sum(len(r["lost_polarity"]) for r in detail),new_wrong=sum(len(r["new_wrong"]) for r in detail),
        lost_decisive=sum(len(r["lost_decisive"]) for r in detail),lost_proof=sum(r["lost_proof"] for r in detail),
        lost_conflict=sum(r["lost_conflict"] for r in detail),new_false_conflict=sum(r["new_false_conflict"] for r in detail),
        ungrounded=sum(r["ungrounded"] for r in detail),excluded=sum(len(r["excluded"]) for r in detail),
        authorized=sum(r["authorized"] for r in detail),details=detail)


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,required=True)
    p.add_argument("--model",type=Path,required=True)
    p.add_argument("--output",type=Path,required=True)
    args=p.parse_args()
    manifest=checked(ROOT/"target/round47/source-47b/manifest.json",MANIFEST_SHA)
    sha=sha256_file(args.binary);model=sha256_file(args.model)
    results={}
    args.output.mkdir(parents=True,exist_ok=False)
    for name,(inventory,prior) in SUITES.items():
        rows=checked(ROOT/inventory,INVENTORY_HASHES[name])
        old=checked(ROOT/prior,manifest["artifacts"][prior]["sha256"])
        if old["inventory_sha256"]!=INVENTORY_HASHES[name] or old["after"]["binary_sha256"]!=BASELINE_SHA or old["after"]["model_sha256"]!=model:raise ValueError("Prior binding mismatch")
        after=evaluate(rows,args.binary,args.model)
        comparison=paired(old["after"]["rows"],after["rows"])
        report=dict(inventory_sha256=INVENTORY_HASHES[name],baseline_report_sha256=manifest["artifacts"][prior]["sha256"],baseline_binary_sha256=BASELINE_SHA,candidate=after,paired=comparison,development_only=True)
        rp=args.output/(name+".json")
        with rp.open("x",encoding="utf-8") as f:json.dump(report,f,sort_keys=True,ensure_ascii=False)
        results[name]=dict(sha256=sha256_file(rp),**{k:v for k,v in comparison.items() if k!="details"})
        print(name,results[name],flush=True)
    if sum(x["n"] for x in results.values())!=636:raise ValueError("Retention inventory count changed")
    summary=dict(baseline_binary_sha256=BASELINE_SHA,candidate_binary_sha256=sha,model_sha256=model,results=results,development_only=True)
    rp=args.output/"summary.json"
    with rp.open("x",encoding="utf-8") as f:json.dump(summary,f,sort_keys=True,indent=2)
    print("summary",sha256_file(rp),flush=True)
if __name__=="__main__":main()
