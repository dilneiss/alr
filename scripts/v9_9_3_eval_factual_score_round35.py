#!/usr/bin/env python3
"""Paired Score transfer diagnostic over the frozen round-35 factual inventory.

The same conditions are assigned explicit ordered scale anchors. This is an
engineering transfer check, not a second independent dataset or training data.
"""
from __future__ import annotations

import argparse
import copy
import json
from pathlib import Path

from v9_9_3_eval_factual_inventory_round35 import inventory
from v9_9_3_eval_policy_applicability_round34 import compare, digest, evaluate
from v9_9_3_eval_decisions_research import sha256_file


def score_inventory():
    cases = copy.deepcopy(inventory())
    for case in cases:
        question = case["request"]["questions"]["choice"]
        criteria = question["criteria"]
        labels = list(criteria)
        question["type"] = "score"
        question["criteria"] = {
            "min": 0,
            "max": len(labels) - 1,
            "levels": [{"description": criteria[label], "value": i}
                       for i, label in enumerate(labels)],
        }
        if case["gold_answer"] is not None:
            case["gold_answer"] = labels.index(case["gold_answer"])
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "candidate", "output"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    if args.output.exists():
        parser.error("Refusing overwrite")
    cases = score_inventory()
    before = evaluate(args.before.resolve(), args.candidate.resolve(), cases)
    after = evaluate(args.after.resolve(), args.candidate.resolve(), cases)
    report = {
        "development_only": True,
        "formal_qualification": False,
        "independent_human_review": False,
        "derived_from_choice_inventory": True,
        "training_data": False,
        "inventory_sha256": digest(json.dumps(cases, sort_keys=True, ensure_ascii=False,
                                               separators=(",", ":"))),
        "script_sha256": sha256_file(Path(__file__)),
        "parent_inventory_script_sha256": sha256_file(Path(__file__).with_name(
            "v9_9_3_eval_factual_inventory_round35.py")),
        "harness_sha256": sha256_file(Path(__file__).with_name(
            "v9_9_3_eval_policy_applicability_round34.py")),
        "inventory": cases,
        "before": before,
        "after": after,
        "comparison": compare(before, after),
    }
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(report, stream, ensure_ascii=False, allow_nan=False, indent=2)
        stream.write("\n")
    print(json.dumps({"before": before["summary"], "after": after["summary"],
                      "comparison": report["comparison"]}, indent=2))


if __name__ == "__main__":
    main()
