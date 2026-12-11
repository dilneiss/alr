#!/usr/bin/env python3
"""Audit Score exactness and regressions on the frozen development partition.

The source and answer-key inventories must match. This analysis must never
open the exposed V2 validation partition or the sealed final partition.
"""

import argparse
import hashlib
import json
import math
from pathlib import Path

from compare_kit_noul_round93 import compare, keyed, load


def acceptable_values(expected):
    values = expected if isinstance(expected, list) else [expected]
    return [
        float(value)
        for value in values
        if isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    ]


def exact(record):
    value = record["predicted"]
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
        and any(abs(value - accepted) <= 1e-6 for accepted in acceptable_values(record["expected"]))
    )


def nearest_error(record):
    value = record["predicted"]
    accepted = acceptable_values(record["expected"])
    if not isinstance(value, (int, float)) or isinstance(value, bool) or not math.isfinite(value):
        return None
    return min((abs(value - accepted_value) for accepted_value in accepted), default=None)


def score_metrics(doc):
    records = [r for r in doc["raw"]["records"] if r["primitive"] == "score"]
    if not records:
        raise ValueError("Score inventory must not be empty")
    exact_hits = sum(exact(r) for r in records)
    errors = [value for r in records if (value := nearest_error(r)) is not None]
    # The historical global ECE uses a *one-level-tolerant* Score label.
    # It can look good even when the emitted numeric score is never exact.
    # Record a separate exact-score calibration diagnostic without fitting a
    # new calibrator or changing any historical production acceptance gate.
    exact_bins = {}
    exact_brier = 0.0
    for record in records:
        confidence = record["confidence"]
        if (
            not isinstance(confidence, (int, float))
            or isinstance(confidence, bool)
            or not math.isfinite(confidence)
            or not 0 <= confidence <= 1
        ):
            raise ValueError("Score confidence must be finite and within [0, 1]")
        key = min(9, int(confidence * 10))
        exact_bins.setdefault(key, []).append((float(confidence), float(exact(record))))
        exact_brier += (float(confidence) - float(exact(record))) ** 2
    exact_ece = sum(
        len(group)
        / len(records)
        * abs(
            sum(confidence for confidence, _ in group) / len(group)
            - sum(correct for _, correct in group) / len(group)
        )
        for group in exact_bins.values()
    )
    summary = {
        "total": len(records),
        "exact": exact_hits,
        "exact_rate": exact_hits / len(records),
        "historical_tolerant": sum(r["correct"] for r in records),
        "abstained": sum(r["abstained"] for r in records),
        "mae_observable": sum(errors) / len(errors) if errors else None,
        "mae_observation_count": len(errors),
        "high_confidence_errors": sum(
            not r["correct"] for r in records
            if not r["abstained"] and r["confidence"] >= 0.80
        ),
        "high_confidence_count": sum(
            not r["abstained"] and r["confidence"] >= 0.80 for r in records
        ),
        "exact_score_ece_raw": exact_ece,
        "exact_score_brier_raw": exact_brier / len(records),
        "exact_high_confidence_errors": sum(
            not exact(r) for r in records
            if not r["abstained"] and r["confidence"] >= 0.80
        ),
    }
    reported = next(
        (value for value in doc["raw"]["by_primitive"] if value["primitive"] == "score"),
        None,
    )
    if reported is None:
        raise ValueError("Score primitive aggregation missing")
    if "exact_matches" in reported and reported["exact_matches"] != exact_hits:
        raise ValueError("source evaluator and independent exact-score oracle disagree")
    if "exact_accuracy" in reported and abs(reported["exact_accuracy"] - summary["exact_rate"]) > 1e-9:
        raise ValueError("source evaluator and independent exact-accuracy oracle disagree")
    return summary


def audit(before_path, after_path, source_path):
    original, original_hash = load(before_path)
    candidate, candidate_hash = load(after_path)
    if original["partition"] != "dev" or candidate["partition"] != "dev":
        raise ValueError("Score research must use the development partition only")
    paired = compare(before_path, after_path)
    prior = keyed(original["raw"]["records"])
    current = keyed(candidate["raw"]["records"])
    score_changes = []
    for key, before in prior.items():
        if before["primitive"] != "score":
            continue
        after = current[key]
        if (
            before["predicted"] != after["predicted"]
            or before["correct"] != after["correct"]
            or before["abstained"] != after["abstained"]
            or before["confidence"] != after["confidence"]
            or before.get("probabilities") != after.get("probabilities")
        ):
            score_changes.append({
                "key": list(key),
                "accepted_labels": acceptable_values(before["expected"]),
                "before_score": before["predicted"],
                "after_score": after["predicted"],
                "before_exact": exact(before),
                "after_exact": exact(after),
                "before_historical_correct": before["correct"],
                "after_historical_correct": after["correct"],
                "before_abstained": before["abstained"],
                "after_abstained": after["abstained"],
                "before_confidence": before["confidence"],
                "after_confidence": after["confidence"],
                "before_probabilities": before.get("probabilities"),
                "after_probabilities": after.get("probabilities"),
            })
    old_metrics = score_metrics(original)
    new_metrics = score_metrics(candidate)
    non_score_changed = [
        change for change in paired["changed"]
        if change["primitive"] != "score"
    ]
    exact_regressions = sum(
        change["before_exact"] and not change["after_exact"]
        for change in score_changes
    )
    tolerant_regressions = sum(
        change["before_historical_correct"] and not change["after_historical_correct"]
        for change in score_changes
    )
    return {
        "schema": 1,
        "decision": "research_only_not_promoted",
        "partition": "dev",
        "catalog_sha256": original["dataset_sha256"],
        "source_sha256": hashlib.sha256(source_path.read_bytes()).hexdigest(),
        "before_sha256": original_hash,
        "after_sha256": candidate_hash,
        "before_score": old_metrics,
        "after_score": new_metrics,
        "score_changes": score_changes,
        "non_score_changes": non_score_changed,
        "score_exact_regressions": exact_regressions,
        "score_tolerant_regressions": tolerant_regressions,
        "by_primitive": paired["paired"],
        "global_accuracy_before": original["raw"]["summary"]["raw_agreement"],
        "global_accuracy_after": candidate["raw"]["summary"]["raw_agreement"],
        "global_ece_before": original["raw"]["calibration"]["ece"],
        "global_ece_after": candidate["raw"]["calibration"]["ece"],
        "acceptance_on_development_only": (
            new_metrics["exact"] >= old_metrics["exact"]
            and new_metrics["historical_tolerant"] >= old_metrics["historical_tolerant"]
            and exact_regressions == 0
            and tolerant_regressions == 0
            and new_metrics["exact_score_brier_raw"] <= old_metrics["exact_score_brier_raw"]
            and (
                new_metrics["exact"] > old_metrics["exact"]
                or new_metrics["exact_high_confidence_errors"]
                < old_metrics["exact_high_confidence_errors"]
                or new_metrics["exact_score_brier_raw"]
                < old_metrics["exact_score_brier_raw"]
            )
            and not non_score_changed
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", required=True, type=Path)
    parser.add_argument("--after", required=True, type=Path)
    parser.add_argument("--source", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if args.output.exists():
        parser.error("audit output exists; refusing to overwrite")
    result = audit(args.before, args.after, args.source)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf8")
    print(json.dumps({
        "score_before": result["before_score"],
        "score_after": result["after_score"],
        "score_changes": len(result["score_changes"]),
        "non_score_changes": len(result["non_score_changes"]),
        "score_exact_regressions": result["score_exact_regressions"],
        "score_tolerant_regressions": result["score_tolerant_regressions"],
        "global_ece": [result["global_ece_before"], result["global_ece_after"]],
        "acceptance_on_development_only": result["acceptance_on_development_only"],
    }, ensure_ascii=False))


if __name__ == "__main__":
    main()
