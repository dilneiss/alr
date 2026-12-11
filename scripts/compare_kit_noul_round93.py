#!/usr/bin/env python3
"""Pair frozen Kit-JEV V2 evaluations without reopening the sealed partition.

The reports are produced by the committed v3_runner with identical dataset
and partition identities. Records are aligned by app, question and occurrence
within that app, because the same question ID can appear in multiple cases.
"""

import argparse
import collections
import hashlib
import json
from pathlib import Path

ALLOWED_PARTITIONS = {"dev", "validation"}
PRIMITIVES = ("choice", "noul", "score")


def load(path):
    raw = path.read_bytes()
    doc = json.loads(raw)
    if doc.get("partition") not in ALLOWED_PARTITIONS:
        raise ValueError("only dev and validation are eligible for this comparison")
    if doc.get("invariants") != "ok":
        raise ValueError("unverified report arithmetic")
    rows = doc["raw"]["records"]
    if len(rows) != doc["raw"]["checks"]:
        raise ValueError("record count and reported checks disagree")
    if sum(item["summary"]["total"] for item in doc["raw"]["by_primitive"]) != len(rows):
        raise ValueError("primitive totals and records disagree")
    return doc, hashlib.sha256(raw).hexdigest()


def keyed(rows):
    occurrences = collections.Counter()
    result = {}
    for row in rows:
        base = (row["app"], row["question"])
        key = (*base, occurrences[base])
        occurrences[base] += 1
        result[key] = row
    return result


def summary(rows):
    report = {}
    for primitive in PRIMITIVES:
        subset = [row for row in rows if row["primitive"] == primitive]
        correct = sum(bool(row["correct"]) for row in subset)
        abstained = sum(bool(row["abstained"]) for row in subset)
        decided = len(subset) - abstained
        confident = [
            row for row in subset
            if not row["abstained"] and row["confidence"] >= 0.80
        ]
        errors = len(confident) - sum(bool(row["correct"]) for row in confident)
        false_positives = 0
        false_negatives = 0
        labeled_binary = 0
        if primitive == "noul":
            for row in subset:
                if not isinstance(row["expected"], bool):
                    continue
                labeled_binary += 1
                predicted = row["predicted"]
                if not isinstance(predicted, (int, float)) or isinstance(predicted, bool):
                    continue
                if row["abstained"]:
                    continue
                if predicted > 0.5 and row["expected"] is False:
                    false_positives += 1
                if predicted < 0.5 and row["expected"] is True:
                    false_negatives += 1
        report[primitive] = {
            "total": len(subset),
            "correct": correct,
            "incorrect": decided - correct,
            "abstained": abstained,
            "coverage": decided / len(subset) if subset else None,
            "raw_accuracy": correct / len(subset) if subset else None,
            "accuracy_on_decided": correct / decided if decided else None,
            "high_confidence_errors": errors,
            "high_confidence_total": len(confident),
            "binary_gold_count": labeled_binary if primitive == "noul" else None,
            "false_positive": false_positives if primitive == "noul" else None,
            "false_negative": false_negatives if primitive == "noul" else None,
        }
    return report


def compare(before_path, after_path):
    before, before_hash = load(before_path)
    after, after_hash = load(after_path)
    for key in ("partition", "dataset_sha256", "engine_version"):
        if before[key] != after[key]:
            raise ValueError(f"mismatched report identity: {key}")
    prior = keyed(before["raw"]["records"])
    current = keyed(after["raw"]["records"])
    if prior.keys() != current.keys():
        raise ValueError("missing or extra app/question occurrences")
    changed = []
    paired = collections.defaultdict(lambda: collections.Counter())
    for key, old in prior.items():
        new = current[key]
        for field in ("app", "question", "primitive", "expected", "category"):
            if old[field] != new[field]:
                raise ValueError(f"paired record does not match for {key}: {field}")
        kind = old["primitive"]
        if old["correct"] != new["correct"]:
            label = "recovered" if new["correct"] else "regressed"
            paired[kind][label] += 1
        if old["abstained"] != new["abstained"]:
            paired[kind]["new_abstentions" if new["abstained"] else "resolved_abstentions"] += 1
        if (old["predicted"] != new["predicted"]
                or old["correct"] != new["correct"]
                or old["abstained"] != new["abstained"]):
            paired[kind]["changed_predictions"] += 1
            changed.append({
                "key": list(key),
                "primitive": kind,
                "expected": old["expected"],
                "before": {
                    "predicted": old["predicted"],
                    "correct": old["correct"],
                    "abstained": old["abstained"],
                    "confidence": old["confidence"],
                },
                "after": {
                    "predicted": new["predicted"],
                    "correct": new["correct"],
                    "abstained": new["abstained"],
                    "confidence": new["confidence"],
                },
            })
    before_metrics = summary(list(prior.values()))
    after_metrics = summary(list(current.values()))
    return {
        "schema": 1,
        "partition": before["partition"],
        "dataset_sha256": before["dataset_sha256"],
        "before_sha256": before_hash,
        "after_sha256": after_hash,
        "before": before_metrics,
        "after": after_metrics,
        "before_ece": before["raw"]["calibration"]["ece"],
        "after_ece": after["raw"]["calibration"]["ece"],
        "paired": {k: dict(v) for k, v in paired.items()},
        "changed": changed,
        "total": len(prior),
        "status": "research_only_not_promoted",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.exists():
        parser.error("comparison output already exists; refusing overwrite")
    result = compare(args.before, args.after)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(result, indent=2, ensure_ascii=False, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({
        "partition": result["partition"],
        "total": result["total"],
        "before": result["before"],
        "after": result["after"],
        "paired": result["paired"],
        "ece": [result["before_ece"], result["after_ece"]],
        "changed": len(result["changed"]),
    }, ensure_ascii=True, sort_keys=True))


if __name__ == "__main__":
    main()
