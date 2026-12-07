#!/usr/bin/env python3
"""C102: verify Score wire compatibility and numeric anchors across CLI builds."""
from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

from v9_9_3_capture_decisions_c101 import (
    check_results, inventory, validate_capture, GATES,
)
from v9_9_3_build_evidence import ROOT, sha, source_snapshot
from verify_v9_9_3_acceptance import measure


def require(condition, message):
    if not condition:
        raise ValueError(message)


def score_anchor(question, level):
    # This diagnostic accepts only the existing single-rubric regression views.
    rubric = question.get("criteria", question)
    levels = rubric if isinstance(rubric, list) else rubric["levels"]
    require(type(level) is int and 0 <= level < len(levels), "invalid awarded level")
    selected = levels[level]
    if isinstance(selected, dict) and selected.get("value") is not None:
        return float(selected["value"])
    low = float(rubric.get("min", 0)) if isinstance(rubric, dict) else 0.
    high = float(rubric.get("max", len(levels)-1)) if isinstance(rubric, dict) else float(len(levels)-1)
    direction = rubric.get("direction", "ascending") if isinstance(rubric, dict) else "ascending"
    p = level / (len(levels)-1)
    return low + p*(high-low) if direction == "ascending" else high - p*(high-low)


def compare(items, before, after):
    changes = []
    counts = Counter()
    by_family = {}
    require(len(items) == len(before["records"]) == len(after["records"]), "incomplete capture")
    for item, old, new in zip(items, before["records"], after["records"]):
        require(item["id"] == old["scenario_id"] == new["scenario_id"], "scenario mismatch")
        a, b = old["response"], new["response"]
        require(a["canonical_probability_trace"] == b["canonical_probability_trace"], "canonical probability drift")
        for qid, question in item["questions"].items():
            left = a["answers"][qid]
            right = b["answers"][qid]
            normalized = dict(right)
            details = right.get("score_details")
            if isinstance(details, dict):
                normalized["score_details"] = {k:v for k,v in details.items() if k != "level_value"}
            if left != normalized:
                changes.append({"id":item["id"]+"/"+qid,
                                "changed_fields":sorted(k for k in set(left)|set(normalized) if left.get(k)!=normalized.get(k))})
            counts["questions"] += 1
            if question["type"] != "score":
                require(not isinstance(details, dict) or "level_value" not in details, "non-Score anchor")
                continue
            counts["score_questions"] += 1
            gold = item["gold"][qid]["gold_answer"]
            if right["status"] != "resolved":
                require(not isinstance(details, dict) or "level_value" not in details, "anchor on abstention")
                continue
            require(isinstance(details, dict) and details.get("level_value") == score_anchor(question, details["level"]),
                    "invalid numeric anchor")
            counts["verified_anchors"] += 1
            exact = right["answer"] == gold
            modal = details["level_value"] == gold
            counts["exact_correct"] += exact
            counts["modal_correct"] += modal
            counts["modal_correct_exact_wrong"] += modal and not exact
            family = by_family.setdefault(item["family"], Counter())
            family["questions"] += 1
            family["exact_correct"] += exact
            family["modal_correct"] += modal
    return dict(counts=dict(counts),by_family={k:dict(v) for k,v in by_family.items()},
                changed_answers=changes,unchanged_answers=counts["questions"]-len(changes))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("before","after","archived-binary","out"):
        p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args()
    require(not a.out.exists(),"output exists")
    old,new=[json.loads(f.read_text(encoding="utf8")) for f in (a.before,a.after)]
    require(old["candidate"]==new["candidate"] and old["inputs"]==new["inputs"],"corpus/model changed")
    require(sha(a.archived_binary)==old["executable"]["sha256"],"old binary archive mismatch")
    snapshot=source_snapshot()
    candidate=ROOT/new["candidate"]["path"]
    binary=ROOT/new["executable"]["path"]
    observed=validate_capture(ROOT,new,candidate,binary,snapshot)
    items,files=inventory(ROOT)
    require(files==old["inputs"],"historical corpus changed")
    historic=check_results(items,old["records"],old["candidate"]["sha256"],
                           old["compiled_source_snapshot"],ROOT/old["executable"]["path"],candidate)
    require(historic==old["regression"],"historical raw capture changed")
    result=compare(items,old,new)
    result.update(development_only=True,formal_qualification=False,promotion_eligible=False,
                  before_sha256=sha(a.before),after_sha256=sha(a.after),
                  archived_binary_sha256=sha(a.archived_binary),source_snapshot_sha256=snapshot,
                  base_sha256=new["candidate"]["sha256"],
                  before_metrics={g:measure(g,historic["observations"][g],{}) for g in GATES},
                  after_metrics={g:measure(g,observed[g],{}) for g in GATES},
                  limitations=["Ordinal correctness is diagnostic only; D01 continues exact answer comparison.",
                               "Existing regression corpus only, not independent review.",
                               "Archived old binary verified by hash, not re-executed."])
    require(source_snapshot()==snapshot and sha(binary)==new["executable"]["sha256"],"source or binary drift")
    with a.out.open("x",encoding="utf8") as f:json.dump(result,f,indent=2,allow_nan=False);f.write("\n")
    print(json.dumps(result,indent=1))


if __name__=="__main__":
    main()
