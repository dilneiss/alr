#!/usr/bin/env python3
"""Audit Score residual errors by rubric, without using gold labels for inference.

The development-only diagnostic joins existing predictions to question-level
rubrics after inference. It never invokes a classifier, modifies a model, or
accesses validation, calibration, or sealed-final examples.
"""

import argparse
from collections import defaultdict
import hashlib
import json
from pathlib import Path

from compare_kit_noul_round93 import keyed
from compare_kit_score_round95 import exact, nearest_error, score_metrics


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def rubric_key(criteria):
    data = json.dumps(criteria, ensure_ascii=False, sort_keys=True, separators=(",", ":"))
    return hashlib.sha256(data.encode("utf-8")).hexdigest()[:16]


def rubric_index(catalog, app_in_dev):
    index = {}
    for app in catalog["apps"]:
        if not app.get("modelo") or app["id"] not in app_in_dev:
            continue
        for case in app.get("casos", []):
            request = case["request"]
            for question_id, question in sorted(request["questions"].items()):
                if question.get("type") != "score" or question_id not in case.get("esperado", {}):
                    continue
                key = (app["id"], question_id)
                index.setdefault(key, []).append(question.get("criteria"))
    return index


def audit(baseline, candidate, catalog):
    if baseline.get("partition") != "dev" or candidate.get("partition") != "dev":
        raise ValueError("only dev partition is permitted")
    if baseline.get("dataset_sha256") != candidate.get("dataset_sha256"):
        raise ValueError("catalog hashes differ")

    before = keyed(baseline["raw"]["records"])
    after = keyed(candidate["raw"]["records"])
    if before.keys() != after.keys():
        raise ValueError("candidate changed the frozen inventory")
    for key in before:
        if before[key]["expected"] != after[key]["expected"] or before[key]["primitive"] != after[key]["primitive"]:
            raise ValueError("gold labels or primitives changed")

    all_apps = {key[0] for key, row in before.items() if row["primitive"] == "score"}
    rubrics = rubric_index(catalog, all_apps)
    score_keys = sorted(key for key, row in before.items() if row["primitive"] == "score")
    groups = defaultdict(lambda: {"total": 0, "baseline_exact": 0, "candidate_exact": 0,
                                  "baseline_tolerant": 0, "candidate_tolerant": 0,
                                  "baseline_uniform": 0, "candidate_uniform": 0,
                                  "regressions_exact": 0, "regressions_tolerant": 0,
                                  "mae_sum": 0.0, "mae_count": 0, "apps": set(),
                                  "unresolved": [], "changed": 0})
    for app, question, occurrence in score_keys:
        criteria_list = rubrics.get((app, question), [])
        if occurrence >= len(criteria_list) or not criteria_list[occurrence]:
            raise ValueError("rubric inventory mismatch")
        criteria = criteria_list[occurrence]
        digest = rubric_key(criteria)
        old = before[(app, question, occurrence)]
        new = after[(app, question, occurrence)]
        old_exact = exact(old)
        new_exact = exact(new)
        old_uniform = len(old["probabilities"]) == 4 and all(
            abs(p - 0.25) < 1e-6 for p in old["probabilities"].values())
        new_uniform = len(new["probabilities"]) == 4 and all(
            abs(p - 0.25) < 1e-6 for p in new["probabilities"].values())
        group = groups[digest]
        group["total"] += 1
        group["apps"].add(app)
        group["baseline_exact"] += old_exact
        group["candidate_exact"] += new_exact
        group["baseline_tolerant"] += bool(old["correct"])
        group["candidate_tolerant"] += bool(new["correct"])
        group["baseline_uniform"] += old_uniform
        group["candidate_uniform"] += new_uniform
        group["regressions_exact"] += old_exact and not new_exact
        group["regressions_tolerant"] += bool(old["correct"]) and not bool(new["correct"])
        group["changed"] += old["predicted"] != new["predicted"]
        error = nearest_error(new)
        if error is not None:
            group["mae_sum"] += error
            group["mae_count"] += 1
        if not new_exact:
            # Per-item labels are retained ONLY in this diagnostic, after inference.
            group["unresolved"].append({
                "app": app, "question": question, "occurrence": occurrence,
                "accepted": new["expected"], "predicted": new["predicted"],
                "confidence": new["confidence"], "tolerant": new["correct"],
                "uniform": new_uniform, "error": error,
            })

    results = []
    for digest, group in sorted(groups.items()):
        n = group.pop("mae_count")
        total_error = group.pop("mae_sum")
        group["apps"] = sorted(group["apps"])
        group["mae"] = total_error / n if n else None
        group["rubric_digest16"] = digest
        group["unresolved"].sort(key=lambda row: (row["app"], row["question"], row["occurrence"]))
        results.append(group)
    total = len(score_keys)
    if sum(group["total"] for group in results) != total:
        raise ValueError("group counts do not reconcile")
    return {
        "schema": 1, "partition": "dev", "decision": "diagnostic_only_not_promoted",
        "score_checks": total,
        "baseline_score": score_metrics(baseline),
        "candidate_score": score_metrics(candidate),
        "score_exact_regressions": sum(group["regressions_exact"] for group in results),
        "score_tolerant_regressions": sum(group["regressions_tolerant"] for group in results),
        "non_score_changes": sum(before[key]["predicted"] != after[key]["predicted"] or
                                 before[key]["confidence"] != after[key]["confidence"] or
                                 before[key]["abstained"] != after[key]["abstained"]
                                 for key in before if before[key]["primitive"] != "score"),
        "groups": results,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--catalog", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    if args.out.exists():
        parser.error("output already exists; refusing to overwrite")
    raw_catalog = args.catalog.read_bytes()
    baseline = json.loads(args.baseline.read_text(encoding="utf-8"))
    candidate = json.loads(args.candidate.read_text(encoding="utf-8"))
    if hashlib.sha256(raw_catalog).hexdigest() != baseline["dataset_sha256"]:
        parser.error("catalog hash does not match baseline")
    report = audit(baseline, candidate, json.loads(raw_catalog))
    report["identities"] = {"catalog": sha(args.catalog), "baseline": sha(args.baseline),
                            "candidate": sha(args.candidate)}
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({"checks": report["score_checks"],
                      "baseline_exact": report["baseline_score"]["exact"],
                      "candidate_exact": report["candidate_score"]["exact"],
                      "groups": len(report["groups"]),
                      "exact_regressions": report["score_exact_regressions"],
                      "non_score_changes": report["non_score_changes"]}))


if __name__ == "__main__":
    main()
