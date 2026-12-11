#!/usr/bin/env python3
"""Independent, development-only paired Choice audit (no label-driven inference).

Gold labels are used *only* to score already generated predictions. The script
rejects partition, catalog, label and option-inventory drift. It does not read
V2 validation or sealed_final and does not fit calibration parameters.
"""

import argparse
from collections import Counter, defaultdict
import hashlib
import json
import math
from pathlib import Path

from compare_kit_noul_round93 import keyed, load
from compare_kit_score_round95 import exact, score_metrics


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def accepted(record):
    expected = record["expected"]
    values = expected if isinstance(expected, list) else [expected]
    if not values or any(not isinstance(value, str) or not value for value in values):
        raise ValueError("invalid Choice label inventory")
    return frozenset(values)


def validate(row):
    if row["primitive"] != "choice":
        raise ValueError("Choice row required")
    candidates = row["probabilities"]
    if not isinstance(candidates, dict) or not candidates:
        raise ValueError("invalid Choice probability inventory")
    if row["predicted"] not in candidates or not accepted(row).issubset(candidates):
        raise ValueError("missing prediction or accepted candidate")
    if any(not isinstance(p, (int, float)) or isinstance(p, bool)
           or not math.isfinite(p) or p < 0 or p > 1 for p in candidates.values()):
        raise ValueError("Choice probabilities invalid")
    if abs(sum(candidates.values()) - 1) > 0.051:
        raise ValueError("Choice probabilities not normalized")
    confidence = row["confidence"]
    if (not isinstance(confidence, (int, float)) or isinstance(confidence, bool)
            or not math.isfinite(confidence) or not 0 <= confidence <= 1):
        raise ValueError("Choice confidence invalid")
    correct = row["predicted"] in accepted(row) and not row["abstained"]
    if bool(row["correct"]) != correct:
        raise ValueError("Choice source correctness inconsistent with labels")


def choice_metrics(rows):
    if not rows:
        raise ValueError("Choice rows required")
    for row in rows:
        validate(row)
    decided = [r for r in rows if not r["abstained"]]
    hits = sum(r["correct"] for r in rows)
    bins = defaultdict(list)
    for r in decided:
        bins[min(9, int(r["confidence"] * 10))].append(r)
    ece = sum(
        len(group) / len(decided) * abs(
            sum(r["confidence"] for r in group) / len(group)
            - sum(r["correct"] for r in group) / len(group))
        for group in bins.values()
    ) if decided else None
    brier = (sum((r["confidence"] - float(r["correct"])) ** 2 for r in decided)
             / len(decided)) if decided else None
    selective = {}
    for threshold in (0.80, 0.90, 0.95):
        subset = [r for r in decided if r["confidence"] >= threshold]
        good = sum(r["correct"] for r in subset)
        selective[str(threshold)] = {
            "accepted": len(subset),
            "coverage": len(subset) / len(rows),
            "precision": good / len(subset) if subset else None,
            "false_acceptance_rate": (len(subset) - good) / len(subset) if subset else None,
        }
    return {
        "total": len(rows), "correct": hits, "exact_accuracy": hits / len(rows),
        "abstained": len(rows) - len(decided), "coverage": len(decided) / len(rows),
        "selective_precision": hits / len(decided) if decided else None,
        "high_confidence_errors_080": sum(not r["correct"] for r in decided
                                          if r["confidence"] >= 0.80),
        "raw_ece": ece, "raw_binary_correctness_brier": brier,
        "selective": selective,
    }


def source_index(catalog, dev_apps):
    """Compute question occurrences from dev-only app rows; no gold is needed."""
    out = {}
    for app in catalog["apps"]:
        if app["id"] not in dev_apps or not app.get("modelo"):
            continue
        for case in app["casos"]:
            for question_id in sorted(case["esperado"]):
                question = case["request"]["questions"].get(question_id)
                if question is None or question["type"] != "choice":
                    continue
                key = (app["id"], question_id)
                state = case["request"]["state"]
                fields = state if isinstance(state, dict) else {}
                category = ("submitted_text" if "texto" in fields else
                            "submitted_pr" if "pr" in fields else
                            "reference_and_task" if "contexto" in fields and "tarefa" in fields else
                            "reference_and_message" if "mensagem" in fields else "other")
                item = {
                    "surface": category,
                    "quoted_target": "«" in (question.get("instructions") or ""),
                    "option_count": len(question.get("criteria", {})),
                }
                out.setdefault(key, []).append(item)
    return out


def audit(before, after, catalog=None):
    for doc in (before, after):
        if doc.get("partition") != "dev" or doc.get("invariants") != "ok":
            raise ValueError("dev-only and invariant-verified reports required")
    for name in ("dataset_sha256", "engine_version"):
        if before[name] != after[name]:
            raise ValueError("baseline and candidate identities differ: " + name)
    old_map = keyed(before["raw"]["records"])
    new_map = keyed(after["raw"]["records"])
    if old_map.keys() != new_map.keys():
        raise ValueError("Choice or primitive inventory changed")
    for key in old_map:
        old = old_map[key]
        new = new_map[key]
        for name in ("app", "question", "primitive", "expected", "category"):
            if old[name] != new[name]:
                raise ValueError("gold label or primitive drift: " + str(key))
        if old["primitive"] != "choice" and any(old[name] != new[name] for name in
            ("predicted", "correct", "abstained", "confidence", "probabilities")):
            raise ValueError("Score or Noul changed")
        if old["primitive"] == "choice" and set(old["probabilities"]) != set(new["probabilities"]):
            raise ValueError("candidate options drifted")
    old_rows = [r for r in old_map.values() if r["primitive"] == "choice"]
    new_rows = [r for r in new_map.values() if r["primitive"] == "choice"]
    baseline_metric = choice_metrics(old_rows)
    candidate_metric = choice_metrics(new_rows)
    source = source_index(catalog, {r["app"] for r in old_rows}) if catalog is not None else {}
    change = []
    groups = defaultdict(lambda: Counter())
    n_correct_to_wrong = 0
    n_wrong_to_correct = 0
    confidence_changes = 0
    for key, old in old_map.items():
        if old["primitive"] != "choice":
            continue
        new = new_map[key]
        app, question, occurrence = key
        info = {}
        if catalog is not None:
            entries = source.get((app, question), [])
            if occurrence >= len(entries):
                raise ValueError("incomplete catalog question occurrence inventory")
            info = entries[occurrence]
            kind = info["surface"]
        else:
            kind = "unknown"
        group = groups[(app, kind)]
        group["total"] += 1
        group["before_correct"] += bool(old["correct"])
        group["after_correct"] += bool(new["correct"])
        group["before_high_conf_wrong"] += not old["correct"] and old["confidence"] >= 0.80
        group["after_high_conf_wrong"] += not new["correct"] and new["confidence"] >= 0.80
        group["wrong_to_correct"] += not old["correct"] and new["correct"]
        group["correct_to_wrong"] += old["correct"] and not new["correct"]
        n_wrong_to_correct += not old["correct"] and new["correct"]
        n_correct_to_wrong += old["correct"] and not new["correct"]
        confidence_changes += old["confidence"] != new["confidence"]
        if any(old[field] != new[field] for field in
               ("predicted", "correct", "confidence", "abstained", "probabilities")):
            change.append({
                "key": list(key), "source": info,
                "accepted": sorted(accepted(old)),
                "before": {field: old[field] for field in
                           ("predicted", "correct", "confidence", "abstained")},
                "after": {field: new[field] for field in
                          ("predicted", "correct", "confidence", "abstained")},
            })
    summaries = [{"app": app, "surface": kind, **dict(stats)}
                 for (app, kind), stats in sorted(groups.items())]
    return {
        "schema": 1, "partition": "dev", "decision": "research_only_not_promoted",
        "baseline": baseline_metric, "candidate": candidate_metric,
        "score_baseline": score_metrics(before), "score_candidate": score_metrics(after),
        "score_unchanged": True, "noul_unchanged": True,
        "correct_to_wrong": n_correct_to_wrong,
        "wrong_to_correct": n_wrong_to_correct,
        "confidence_changed": confidence_changes,
        "groups": summaries, "changes": change,
    }


def enforce_zero_regressions(report):
    """Fail closed even when recoveries outnumber lost correct predictions.

    This is an evaluation gate, never a training or inference rule. A positive
    aggregate delta cannot hide a regression in an individual development row.
    """
    if report["correct_to_wrong"] != 0:
        raise ValueError(
            "paired Choice regression gate failed: "
            f"{report['correct_to_wrong']} previously correct decisions became wrong"
        )
    if report["candidate"]["correct"] < report["baseline"]["correct"]:
        raise ValueError("paired Choice accuracy below immutable baseline")
    if not report["noul_unchanged"] or not report["score_unchanged"]:
        raise ValueError("non-Choice primitive changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    parser.add_argument("--catalog", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument(
        "--require-zero-regressions", action="store_true",
        help="exit nonzero if any previously correct Choice case becomes wrong",
    )
    args = parser.parse_args()
    if args.out.exists():
        parser.error("output exists: refusing overwrite")
    before, before_hash = load(args.before)
    after, after_hash = load(args.after)
    if before["partition"] != "dev" or after["partition"] != "dev":
        parser.error("development partition only")
    if digest(args.catalog) != before["dataset_sha256"]:
        parser.error("catalog digest mismatch")
    report = audit(before, after, json.loads(args.catalog.read_text(encoding="utf-8")))
    report["identities"] = {
        "baseline_sha256": before_hash,
        "candidate_sha256": after_hash,
        "catalog_sha256": digest(args.catalog),
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps({"baseline": report["baseline"], "candidate": report["candidate"],
                      "wrong_to_correct": report["wrong_to_correct"],
                      "correct_to_wrong": report["correct_to_wrong"],
                      "changed": len(report["changes"]), "groups": len(report["groups"])},
                     ensure_ascii=False))
    if args.require_zero_regressions:
        try:
            enforce_zero_regressions(report)
        except ValueError as exc:
            parser.exit(2, f"regression gate failed: {exc}\n")


if __name__ == "__main__":
    main()
