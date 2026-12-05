#!/usr/bin/env python3
"""Derive V9.9.3 ranking ceilings and rejection attribution from raw Choice cases.

These are diagnostics on the evaluated development splits, not promotion metrics.
No protected partition is read and no acceptance policy is fitted here.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

SPLITS = ("banking77", "clinc150", "v96_unseen_transfer")


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def ratio(numerator: int, denominator: int) -> dict:
    return {"numerator": numerator, "denominator": denominator,
            "value": numerator / denominator if denominator else None}


def analyze_split(raw: dict) -> tuple[dict, dict]:
    cases = raw.get("cases")
    if not isinstance(cases, dict) or cases.get("capture_complete") is not True:
        raise ValueError("full per-item case capture is required")
    ids = cases.get("id")
    missing = cases.get("missing", [])
    if not isinstance(ids, list) or not ids or len(ids) != cases.get("id_total") or len(ids) != cases.get("id_captured"):
        raise ValueError("missing or inconsistent evaluation denominators")
    if cases.get("missing_total", 0) > 0:
        if not isinstance(missing, list) or len(missing) != cases.get("missing_total") or len(missing) != cases.get("missing_captured"):
            raise ValueError("missing or inconsistent evaluation denominators")
    totals = {"id": len(ids), "missing": len(missing)}
    ranks = {k: 0 for k in (1, 3, 5, 10)}
    failures = {"incorrect_top1": 0, "correct_candidate_rejected": 0,
                "incorrect_candidate_accepted": 0, "missing_false_accept": 0,
                "correct_resolution": 0, "accepted": 0}
    reasons: dict[str, int] = {}
    for item in ids:
        if not isinstance(item, dict) or not isinstance(item.get("gold"), str) or not item["gold"]:
            raise ValueError("invalid ID gold label")
        order = item.get("ranking_top_10")
        if not isinstance(order, list) or not order or len(order) > 10:
            raise ValueError("missing or invalid ranking")
        labels = [r.get("label") for r in order if isinstance(r, dict)]
        if len(labels) != len(order) or any(not isinstance(label, str) for label in labels):
            raise ValueError("ranking entries must contain labels")
        for k in ranks:
            ranks[k] += item["gold"] in labels[:k]
        is_abstained = item.get("abstained")
        predicted = item.get("prediction")
        if not isinstance(is_abstained, bool) or (is_abstained and predicted is not None):
            raise ValueError("contradictory abstention/prediction")
        if not is_abstained and not isinstance(predicted, str):
            raise ValueError("accepted decision lacks selected candidate")
        failures["incorrect_top1"] += labels[0] != item["gold"]
        if is_abstained:
            if labels[0] == item["gold"]:
                failures["correct_candidate_rejected"] += 1
                reason = item.get("reason")
                key = reason if isinstance(reason, str) and reason else "reason_unavailable"
                reasons[key] = reasons.get(key, 0) + 1
        else:
            failures["accepted"] += 1
            failures["correct_resolution"] += predicted == item["gold"]
            failures["incorrect_candidate_accepted"] += predicted != item["gold"]
    for item in missing:
        if not isinstance(item, dict) or item.get("gold") is not None:
            raise ValueError("invalid missing-candidate item")
        if not isinstance(item.get("abstained"), bool):
            raise ValueError("missing abstention outcome")
        if item["abstained"] != (item.get("prediction") is None):
            raise ValueError("contradictory missing-candidate result")
        failures["missing_false_accept"] += not item["abstained"]
    if (raw.get("top1_count") != ranks[1]
            or raw.get("correct_resolution_count") != failures["correct_resolution"]
            or raw.get("accepted_count") != failures["accepted"]
            or raw.get("missing_false_accept_count") != failures["missing_false_accept"]
            or raw.get("id_total") != totals["id"]
            or raw.get("missing_total") != totals["missing"]):
        raise ValueError("reported aggregates disagree with raw outcomes")
    ceiling = {"id_sample_count": totals["id"], "missing_sample_count": totals["missing"],
               "top1": ratio(ranks[1], totals["id"]),
               **{f"recall_at_{k}": ratio(ranks[k], totals["id"]) for k in (3, 5, 10)},
               "maximum_resolution_perfect_acceptance": ratio(ranks[1], totals["id"]),
               "maximum_resolution_at_registered_far": ratio(ranks[1], totals["id"]),
               "far_constrained_ceiling_explanation": "Oracle accepts only gold-correct top-1 ID cases and rejects all missing cases; diagnostic upper bound, not a deployable policy.",
               "oracle_rerank_at_10": ratio(ranks[10], totals["id"]),
               "observed_correct_resolution": ratio(failures["correct_resolution"], totals["id"]),
               "observed_missing_far": ratio(failures["missing_false_accept"], totals["missing"])}
    attribution = {"id_sample_count": totals["id"], "missing_sample_count": totals["missing"],
                   "counts": failures, "correct_top1_rejection_reasons": dict(sorted(reasons.items())),
                   "top1_minus_correct_resolution": ranks[1] - failures["correct_resolution"],
                   "unknown_structural_categories": ["entity_mismatch", "negation", "semantic_role",
                       "temporal_scope", "quantitative", "compound_condition", "rubric_interpretation",
                       "applicability", "calibration", "structural_guard"],
                   "note": "Reasons not explicitly emitted by runtime cannot be reliably assigned to a finer failure class."}
    return ceiling, attribution


def analyze(data: dict, source_sha256: str) -> tuple[dict, dict]:
    provenance = data.get("provenance")
    if data.get("kind") != "v9_9_3_per_model_eval" or not isinstance(provenance, dict):
        raise ValueError("expected canonical V9.9.3 per-model evaluation")
    model_sha = provenance.get("model_sha256")
    exe_sha = provenance.get("executable_sha256")
    if any(not isinstance(value, str) or len(value) != 64 for value in (model_sha, exe_sha)):
        raise ValueError("missing candidate or executable identity")
    common = {"status": "diagnostic_not_qualification", "raw_evaluation_sha256": source_sha256,
              "candidate_sha256": model_sha, "executable_sha256": exe_sha,
              "dataset_sha256": provenance.get("dataset_sha256"),
              "operating_point": None}
    ceilings = {"schema": 1, **common, "splits": {}}
    attribution = {"schema": 1, **common, "splits": {}}
    for name in SPLITS:
        ceiling, failures = analyze_split(data.get(name, {}))
        ceilings["splits"][name] = ceiling
        attribution["splits"][name] = failures
    return ceilings, attribution


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    args = parser.parse_args()
    data = json.loads(args.input.read_text(encoding="utf-8"))
    ceilings, attribution = analyze(data, digest(args.input))
    args.out_dir.mkdir(parents=True, exist_ok=True)
    for filename, payload in (("ranking-ceilings.json", ceilings),
                              ("rejection-attribution.json", attribution)):
        (args.out_dir / filename).write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
