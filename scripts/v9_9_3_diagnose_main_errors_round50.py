#!/usr/bin/env python3
"""Evaluation-only diagnostic inventory for 47b's 79 regression errors.

Never import this file in a trainer, rule generator or selection pipeline.
The observed failure mode is not automatically a proven root cause.
"""
from __future__ import annotations
import collections
import hashlib
import json
import re
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]
SOURCE=ROOT/"target/round47/main-47b.json"
SOURCE_SHA="54289f0b4acfe0152bdd693940347f5c66964ddca6985a33a34aa5508326dfdc"
REQUESTS=ROOT/"data/eval/decisions/v9_9/requests"

def sha(data):return hashlib.sha256(data).hexdigest()

def main():
    data=SOURCE.read_bytes()
    if sha(data)!=SOURCE_SHA:raise ValueError("Unexpected report identity")
    obs=json.loads(data)["partitions"]["regression"]["observations"]
    d03={r["id"]:r for r in obs["D03"]}
    d02=collections.defaultdict(list)
    for r in obs["D02"]:d02[r["question_id"]].append(r)
    rows=[]
    for r in obs["D01"]:
        if r["correct"]:continue
        path=REQUESTS/(r["scenario_id"]+".json")
        raw=path.read_bytes(); req=json.loads(raw)
        q=req["questions"][r["question_id"]]
        cited=set(r["cited_evidence_ids"])
        decisive=set(d03[r["id"]]["decisive_evidence_ids"])
        polarity_errors=[x for x in d02[r["id"]] if x["gold_polarity"]!=x["polarity"]]
        evidence=[dict(id=e["id"],excerpt=e["excerpt"],subject_id=e.get("subject_id"),
                       valid_from=e.get("valid_from"),valid_until=e.get("valid_until"),
                       cited=e["id"] in cited,decisive=e["id"] in decisive)
                  for e in req["evidence"]]
        diagnostic=dict(id=r["id"],primitive=r["primitive"],gold=r["gold_answer"],
            actual=r["answer"],status=r["status"],strategy=r["decision_strategy"],
            reasoning=r["reasoning"],confidence=r["confidence"],question=q,
            request_sha256=sha(raw),decisive_ids=sorted(decisive),
            missing_decisive_ids=sorted(decisive-cited),incorrect_polarity=polarity_errors,
            evidence=evidence)
        if r["primitive"]=="score":
            criteria=q.get("criteria") or {}
            levels=q.get("levels") or (criteria.get("levels",[]) if isinstance(criteria,dict) else [])
            anchors=[]
            for level in levels:
                if isinstance(level,dict) and isinstance(level.get("value"),(float,int)):
                    anchors.append(level["value"])
                elif isinstance(level,str) and (m:=re.match(r"^([+-]?\d+(?:\.\d+)?):",level)):
                    anchors.append(float(m.group(1)))
            actual=r["answer"]; gold=r["gold_answer"]
            diagnostic["absolute_error"]=abs(actual-gold)
            diagnostic["explicit_anchors"]=anchors
            if anchors and gold in anchors and actual not in anchors:
                failure="off_anchor_interpolation"
            elif anchors and gold in anchors and actual in anchors:
                failure="incorrect_ordinal_anchor"
            else:
                failure="incorrect_numeric_resolution_without_explicit_anchor_diagnosis"
        elif r["primitive"]=="choice":
            failure=("candidate_abstention" if r["status"]!="resolved" else "incorrect_alternative")
            c=q.get("criteria")
            if isinstance(c,dict):
                diagnostic["expected_description"]=c.get(str(r["gold_answer"]))
                diagnostic["selected_description"]=c.get(str(r["answer"]))
        else:
            failure="proposition_unaddressed_by_attribution"
        diagnostic["observed_failure"]=failure
        diagnostic["grounding_diagnostic"]=(
            "missing_decisive_and_wrong_polarity" if decisive-cited and polarity_errors else
            "missing_decisive" if decisive-cited else
            "wrong_polarity" if polarity_errors else
            "no_missing_gold_decisive_or_wrong_cited_polarity_detected")
        diagnostic["root_cause_status"]="not isolated by this observational diagnostic"
        rows.append(diagnostic)
    if len(rows)!=79:raise ValueError("Unexpected regression failure inventory")
    out=ROOT/"target/round50/error-inventory-v2.json"
    result=dict(evaluation_only=True,source_sha256=SOURCE_SHA,training_allowed=False,
                failures=dict(collections.Counter(r["observed_failure"] for r in rows)),
                grounding=dict(collections.Counter(r["grounding_diagnostic"] for r in rows)),
                rows=rows)
    with out.open("x",encoding="utf-8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True,indent=2)
    print("failure modes",result["failures"],"grounding",result["grounding"])
    print("inventory",len(rows),sha(out.read_bytes()))

if __name__=="__main__":main()
