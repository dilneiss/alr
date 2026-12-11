#!/usr/bin/env python3
"""Compare a dev-only, label-blind semantic Score shadow run with frozen R99.

The runner does not receive expected scores. This separate offline evaluator
joins source-bound predictions to the already-frozen development gold labels.
It refuses an incomplete inventory, duplicate keys and non-dev partitions.
No validation, calibration or sealed-final record is accessed.
"""

import argparse
from collections import Counter, defaultdict
import hashlib
import json
import math
from pathlib import Path

from compare_kit_noul_round93 import keyed
from compare_kit_score_round95 import acceptable_values, exact, nearest_error, score_metrics


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def round_like_rust(value):
    if value < 0:
        return math.ceil(value - 0.5)
    return math.floor(value + 0.5)


def independent_outcome(predicted, expected, abstained):
    if abstained:
        return False, False, None
    accepted = acceptable_values(expected)
    if not accepted or not isinstance(predicted, (int, float)) or isinstance(predicted, bool):
        raise ValueError("invalid predicted or expected ordinal score")
    if not math.isfinite(predicted):
        raise ValueError("nonfinite semantic score")
    return (
        any(abs(predicted - label) <= 1e-6 for label in accepted),
        any(abs(round_like_rust(predicted) - label) <= 1.0 for label in accepted),
        min(abs(predicted - label) for label in accepted),
    )


def selective_calibration(records):
    """Exact-score calibration only over decisions, never over abstentions."""
    if not records:
        return {"ece": None, "brier": None, "n": 0, "high_confidence_n": 0,
                "high_confidence_exact_errors": 0}
    bins = defaultdict(list)
    brier = 0.0
    hc = 0
    hc_errors = 0
    for confidence, correct in records:
        if not isinstance(confidence, (int, float)) or isinstance(confidence, bool) or not math.isfinite(confidence) or not 0 <= confidence <= 1:
            raise ValueError("invalid shadow confidence")
        bins[min(9, int(confidence * 10))].append((confidence, float(correct)))
        brier += (confidence - float(correct)) ** 2
        if confidence >= 0.8:
            hc += 1
            hc_errors += not correct
    ece = sum(len(group) / len(records) * abs(
        sum(c for c, _ in group) / len(group)
        - sum(y for _, y in group) / len(group)
    ) for group in bins.values())
    return {"ece": ece, "brier": brier / len(records), "n": len(records),
            "high_confidence_n": hc, "high_confidence_exact_errors": hc_errors}


def compare_shadow(baseline, shadow):
    if baseline.get("partition") != "dev" or shadow.get("partition") != "dev":
        raise ValueError("only the development partition is allowed")
    if shadow.get("purpose") != "development_only_shadow_not_promoted":
        raise ValueError("shadow research provenance missing")
    if shadow.get("catalog_sha256") != baseline.get("dataset_sha256"):
        raise ValueError("catalog identities disagree")

    baseline_rows = {
        key: row for key, row in keyed(baseline["raw"]["records"]).items()
        if row["primitive"] == "score"
    }
    rows = {}
    for row in shadow["rows"]:
        if "expected" in row or "correct" in row:
            raise ValueError("label leakage into shadow predictions")
        key = (row["app"], row["question"], row["occurrence"])
        if key in rows:
            raise ValueError("duplicate shadow score key")
        rows[key] = row
    if set(rows) != set(baseline_rows) or len(rows) != shadow.get("score_checks"):
        raise ValueError("shadow inventory does not match frozen development Score keys")

    baseline_summary = score_metrics(baseline)
    decided = 0
    exact_count = 0
    tolerant_count = 0
    errors = []
    evidence_count = 0
    confidence_pairs = []
    accepted_regressions = 0
    exact_regressions = 0
    gains = 0
    missed_correct = 0
    by_reason = Counter()
    by_source = Counter()
    uniform = Counter()
    by_app = defaultdict(lambda: Counter())
    for key, prior in baseline_rows.items():
        row = rows[key]
        abstained = row["abstained"]
        if not isinstance(abstained, bool):
            raise ValueError("shadow abstained must be a boolean")
        probs = row["probabilities"]
        if not isinstance(probs, list) or len(probs) != row["levels"] or not all(
            isinstance(p, (int, float)) and not isinstance(p, bool)
            and math.isfinite(p) and 0 <= p <= 1 for p in probs
        ) or abs(sum(probs) - 1) > 1e-3:
            raise ValueError("invalid shadow probability distribution")
        confidence = row["confidence"]
        if abstained:
            if row["predicted"] is not None or confidence != 0:
                raise ValueError("abstentions must carry no numeric prediction or confidence")
        elif not isinstance(row["predicted"], (int, float)) or not math.isfinite(row["predicted"]):
            raise ValueError("invalid decided shadow prediction")
        elif not -1e-6 <= row["predicted"] <= row["levels"] - 1 + 1e-6:
            raise ValueError("score outside the rubric's ordinal scale")

        predicted = row["predicted"]
        is_exact, is_tolerant, error = independent_outcome(predicted, prior["expected"], abstained)
        old_exact = exact(prior)
        was_uniform = len(prior["probabilities"]) == 4 and all(
            abs(p - 0.25) < 1e-6 for p in prior["probabilities"].values()
        )
        by_source[row["target_source"]] += 1
        by_reason[row["reason"]] += 1
        by_app[prior["app"]]["total"] += 1
        if abstained:
            by_app[prior["app"]]["abstained"] += 1
            missed_correct += bool(prior["correct"])
        else:
            decided += 1
            exact_count += is_exact
            tolerant_count += is_tolerant
            errors.append(error)
            confidence_pairs.append((confidence, is_exact))
            evidence_count += row["support_count"]
            by_app[prior["app"]]["exact"] += is_exact
            by_app[prior["app"]]["tolerant"] += is_tolerant
            accepted_regressions += bool(prior["correct"]) and not is_tolerant
            exact_regressions += old_exact and not is_exact
            gains += is_exact and not old_exact
        if was_uniform:
            uniform["total"] += 1
            uniform["abstained"] += abstained
            uniform["exact"] += is_exact
            uniform["tolerant"] += is_tolerant

    total = len(baseline_rows)
    return {
        "decision": "research_only_not_promoted",
        "partition": "dev",
        "score_total": total,
        "baseline": baseline_summary,
        "shadow": {
            "total": total,
            "decided": decided,
            "abstained": total - decided,
            "coverage": decided / total,
            "exact_all": exact_count,
            "tolerant_all": tolerant_count,
            "selective_exact_accuracy": exact_count / decided if decided else None,
            "selective_tolerant_accuracy": tolerant_count / decided if decided else None,
            "mae_decided_only": sum(errors) / decided if decided else None,
            "mean_supporting_evidence_count": evidence_count / decided if decided else None,
            "calibration_exact_decided_only": selective_calibration(confidence_pairs),
            "exact_regressions_on_decided": exact_regressions,
            "tolerant_regressions_on_decided": accepted_regressions,
            "correct_baseline_items_abstained": missed_correct,
            "exact_improvements_on_decided": gains,
            "base_uniform_4_level_subset": dict(uniform),
            "by_target_source": dict(by_source),
            "by_reason": dict(by_reason),
            "by_app": {app: dict(counts) for app, counts in sorted(by_app.items())},
        },
        "production_candidate": False,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--shadow", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.out.exists():
        parser.error("refusing to overwrite research output")
    baseline = json.loads(args.baseline.read_text(encoding="utf-8"))
    shadow = json.loads(args.shadow.read_text(encoding="utf-8"))
    result = compare_shadow(baseline, shadow)
    result.update({"schema": 1, "baseline_sha256": digest(args.baseline),
                   "shadow_sha256": digest(args.shadow),
                   "model_sha256": shadow["model_sha256"],
                   "catalog_sha256": shadow["catalog_sha256"],
                   "specialist": shadow["specialist"]})
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({"model": result["specialist"], "baseline_exact": result["baseline"]["exact"],
                      "shadow": {k: v for k, v in result["shadow"].items()
                                 if k != "by_app" and k != "by_reason"}}, ensure_ascii=False))


if __name__ == "__main__":
    main()
