#!/usr/bin/env python3
"""Fail-closed, development-only paired Noul audit for R109.

Gold labels are read only after inference to score predictions. The audit
rejects catalog/partition/label drift and any Choice or Score regression.
Noul probability, confidence, evidence-state and strategy diagnostics are
reported separately; no calibration parameter is fitted here.
"""

import argparse
from collections import Counter
import hashlib
import json
import math
from pathlib import Path

from compare_kit_noul_round93 import keyed, load


def _finite_probability(value, label):
    if (not isinstance(value, (int, float)) or isinstance(value, bool)
            or not math.isfinite(value) or not 0.0 <= value <= 1.0):
        raise ValueError(f"{label} must be a finite probability")
    return float(value)


def noul_metrics(rows):
    if not rows:
        raise ValueError("Noul records are required")
    bins = {}
    brier_sum = 0.0
    brier_decided_sum = 0.0
    decided = []
    false_positive = 0
    false_negative = 0
    state_counts = Counter()
    strategy_counts = Counter()
    for row in rows:
        if row["primitive"] != "noul" or not isinstance(row["expected"], bool):
            raise ValueError("Noul rows with boolean gold are required")
        p_true = _finite_probability(row["predicted"], "Noul prediction")
        confidence = _finite_probability(row["confidence"], "Noul confidence")
        gold = row["expected"]
        abstained = bool(row["abstained"])
        if abstained:
            if abs(p_true - 0.5) > 1e-6:
                raise ValueError("Noul abstention must preserve p(true)=0.5")
        else:
            prediction = p_true > 0.5
            if bool(row["correct"]) != (prediction is gold):
                raise ValueError("Noul correctness is inconsistent with p(true) and gold")
            decided.append(row)
            brier_decided_sum += (p_true - float(gold)) ** 2
            bins.setdefault(min(9, int(confidence * 10)), []).append(
                (confidence, bool(row["correct"]))
            )
            if prediction and not gold:
                false_positive += 1
            if not prediction and gold:
                false_negative += 1
        brier_sum += (p_true - float(gold)) ** 2
        state_counts[row.get("evidence_state") or "unreported"] += 1
        strategy_counts[row.get("strategy") or "unreported"] += 1

    total = len(rows)
    correct = sum(bool(row["correct"]) for row in rows)
    abstentions = sum(bool(row["abstained"]) for row in rows)
    errors = len(decided) - sum(bool(row["correct"]) for row in decided)
    ece = sum(
        len(group) / len(decided) * abs(
            sum(conf for conf, _ in group) / len(group)
            - sum(float(ok) for _, ok in group) / len(group)
        )
        for group in bins.values()
    ) if decided else None
    selective = {}
    for threshold in (0.80, 0.90, 0.95):
        accepted = [row for row in decided if row["confidence"] >= threshold]
        good = sum(bool(row["correct"]) for row in accepted)
        selective[str(threshold)] = {
            "accepted": len(accepted),
            "coverage": len(accepted) / total,
            "precision": good / len(accepted) if accepted else None,
            "false_acceptance_rate": (len(accepted) - good) / len(accepted)
            if accepted else None,
        }
    return {
        "total": total,
        "correct": correct,
        "incorrect_decided": errors,
        "abstentions": abstentions,
        "coverage": len(decided) / total,
        "raw_accuracy_including_abstentions": correct / total,
        "accuracy_on_decided": correct / len(decided) if decided else None,
        "false_positive": false_positive,
        "false_negative": false_negative,
        "high_confidence_errors_080": sum(
            not row["correct"] for row in decided if row["confidence"] >= 0.80
        ),
        "high_confidence_total_080": sum(
            row["confidence"] >= 0.80 for row in decided
        ),
        "ece_decided_raw": ece,
        "brier_all_raw": brier_sum / total,
        "brier_decided_raw": brier_decided_sum / len(decided) if decided else None,
        "selective": selective,
        "evidence_states": dict(sorted(state_counts.items())),
        "strategies": dict(sorted(strategy_counts.items())),
    }


def audit_docs(before, after):
    for doc in (before, after):
        if doc.get("partition") != "dev" or doc.get("invariants") != "ok":
            raise ValueError("development-only invariant-verified reports required")
    for field in ("dataset_sha256", "engine_version"):
        if before.get(field) != after.get(field):
            raise ValueError(f"report identity drift: {field}")
    old_map = keyed(before["raw"]["records"])
    new_map = keyed(after["raw"]["records"])
    if old_map.keys() != new_map.keys():
        raise ValueError("app/question/occurrence inventory changed")

    changed = []
    recovered = 0
    regressed = 0
    resolved_abstentions = 0
    new_abstentions = 0
    for key, old in old_map.items():
        new = new_map[key]
        for field in ("app", "question", "primitive", "expected", "category"):
            if old[field] != new[field]:
                raise ValueError(f"paired record identity drift: {key} {field}")
        primitive = old["primitive"]
        fields = ("predicted", "correct", "abstained", "confidence", "probabilities")
        if primitive != "noul":
            if any(old[field] != new[field] for field in fields):
                raise ValueError(f"non-Noul regression or drift: {key}")
            continue
        if old["correct"] and not new["correct"]:
            regressed += 1
        if not old["correct"] and new["correct"]:
            recovered += 1
        if old["abstained"] and not new["abstained"]:
            resolved_abstentions += 1
        if not old["abstained"] and new["abstained"]:
            new_abstentions += 1
        if any(old[field] != new[field] for field in fields):
            changed.append({
                "key": list(key),
                "expected": old["expected"],
                "before": {field: old[field] for field in fields[:4]},
                "after": {field: new[field] for field in fields[:4]},
                "before_strategy": old.get("strategy"),
                "after_strategy": new.get("strategy"),
                "before_evidence_state": old.get("evidence_state"),
                "after_evidence_state": new.get("evidence_state"),
            })

    old_noul = [row for row in old_map.values() if row["primitive"] == "noul"]
    new_noul = [row for row in new_map.values() if row["primitive"] == "noul"]
    if regressed:
        raise ValueError(f"Noul exact regressions detected: {regressed}")
    return {
        "schema": 1,
        "partition": "dev",
        "decision": "research_only_not_promoted",
        "baseline": noul_metrics(old_noul),
        "candidate": noul_metrics(new_noul),
        "global_ece_before": before["raw"]["calibration"]["ece"],
        "global_ece_after": after["raw"]["calibration"]["ece"],
        "recovered": recovered,
        "regressed": regressed,
        "resolved_abstentions": resolved_abstentions,
        "new_abstentions": new_abstentions,
        "changed": changed,
        "choice_unchanged": True,
        "score_unchanged": True,
        "total_records": len(old_map),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    parser.add_argument("--catalog", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.output.exists():
        parser.error("output exists; refusing overwrite")
    before, before_hash = load(args.before)
    after, after_hash = load(args.after)
    catalog_hash = hashlib.sha256(args.catalog.read_bytes()).hexdigest()
    if catalog_hash != before["dataset_sha256"]:
        parser.error("catalog digest mismatch")
    report = audit_docs(before, after)
    report["identities"] = {
        "baseline_sha256": before_hash,
        "candidate_sha256": after_hash,
        "catalog_sha256": catalog_hash,
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(
        json.dumps(report, indent=2, ensure_ascii=False, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({
        "baseline": report["baseline"],
        "candidate": report["candidate"],
        "recovered": report["recovered"],
        "regressed": report["regressed"],
        "resolved_abstentions": report["resolved_abstentions"],
        "new_abstentions": report["new_abstentions"],
        "global_ece": [report["global_ece_before"], report["global_ece_after"]],
        "choice_unchanged": report["choice_unchanged"],
        "score_unchanged": report["score_unchanged"],
    }, ensure_ascii=True, sort_keys=True))


if __name__ == "__main__":
    main()
