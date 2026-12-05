#!/usr/bin/env python3
"""Aggregate the five-seed ranking ceilings and rejection attribution.

Reads the per-seed diagnostics produced by ``v9_9_3_analyze_cases.py`` and writes
one matched table. These are diagnostics on development evaluation splits, not
promotion metrics: no partition is read twice and no acceptance policy is fitted.
"""
from __future__ import annotations

import json
import statistics
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
SEEDS = (101, 102, 103, 104, 105)
SPLITS = ("banking77", "clinc150", "v96_unseen_transfer")


def load(seed: int, name: str) -> dict:
    path = AUDIT / "diagnostics" / f"seed{seed}" / name
    return json.loads(path.read_text(encoding="utf-8"))


def main() -> int:
    result = {"schema": 1, "round": "v9.9.3", "status": "diagnostic_not_qualification",
              "seeds": {}, "summary": {}}
    for seed in SEEDS:
        ceilings = load(seed, "ranking-ceilings.json")
        attribution = load(seed, "rejection-attribution.json")
        result["seeds"][str(seed)] = {
            "candidate_sha256": ceilings["candidate_sha256"],
            "executable_sha256": ceilings["executable_sha256"],
            "splits": {
                split: {
                    "top1": ceilings["splits"][split]["top1"]["value"],
                    "recall_at_3": ceilings["splits"][split]["recall_at_3"]["value"],
                    "recall_at_10": ceilings["splits"][split]["recall_at_10"]["value"],
                    "correct_resolution": ceilings["splits"][split]["observed_correct_resolution"]["value"],
                    "missing_far": ceilings["splits"][split]["observed_missing_far"]["value"],
                    "counts": attribution["splits"][split]["counts"],
                    "top1_minus_correct_resolution": attribution["splits"][split]["top1_minus_correct_resolution"],
                }
                for split in SPLITS
            },
        }
    for split in SPLITS:
        result["summary"][split] = {
            "top1_mean": statistics.mean(result["seeds"][str(s)]["splits"][split]["top1"] for s in SEEDS),
            "top1_std": statistics.stdev(result["seeds"][str(s)]["splits"][split]["top1"] for s in SEEDS),
            "correct_resolution_mean": statistics.mean(
                result["seeds"][str(s)]["splits"][split]["correct_resolution"] for s in SEEDS),
            "correct_resolution_std": statistics.stdev(
                result["seeds"][str(s)]["splits"][split]["correct_resolution"] for s in SEEDS),
            "correct_candidate_rejected_mean": statistics.mean(
                result["seeds"][str(s)]["splits"][split]["counts"]["correct_candidate_rejected"] for s in SEEDS),
            "incorrect_candidate_accepted_mean": statistics.mean(
                result["seeds"][str(s)]["splits"][split]["counts"]["incorrect_candidate_accepted"] for s in SEEDS),
            "incorrect_top1_mean": statistics.mean(
                result["seeds"][str(s)]["splits"][split]["counts"]["incorrect_top1"] for s in SEEDS),
        }
    out = AUDIT / "five-seed-diagnostics.json"
    out.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {out.relative_to(ROOT).as_posix()}")
    for split in SPLITS:
        summary = result["summary"][split]
        print(f"{split}: top1 {summary['top1_mean']:.4f} (sd {summary['top1_std']:.4f}), "
              f"cr {summary['correct_resolution_mean']:.4f} (sd {summary['correct_resolution_std']:.4f}), "
              f"correct_rejected {summary['correct_candidate_rejected_mean']:.1f}, "
              f"wrong_accepted {summary['incorrect_candidate_accepted_mean']:.1f}, "
              f"top1_wrong {summary['incorrect_top1_mean']:.1f}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
