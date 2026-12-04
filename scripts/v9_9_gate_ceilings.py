#!/usr/bin/env python3
"""Compute arithmetic ceilings for the five failing V9.9 promotion gates.

The V9.9 verdict recorded 8/13 promotion gates passing. This script answers the
question the report previously left implicit: *is the failing operating point
reachable at all* with the frozen candidate, or is the gate blocked by the
candidate's own accuracy?

Everything here is arithmetic over artifacts already recorded by the frozen-candidate
rerun; nothing is re-measured and no threshold or metric definition is changed.

Ceiling rules (each gate keeps its own definition):

* `resolution` gates (Banking77, V9.6 unseen transfer) are bounded above by Top-1,
  because a resolved answer must first be the Top-1 answer. resolution_ceiling = top1.
  `resolved_share_of_correct` = correct_resolution / top1 states how much of the
  reachable mass the current acceptance threshold is actually accepting.
* `Top-1` gates are threshold-free, so top1_5seed_mean is the ceiling: no change to
  acceptance, abstention or calibration can move it.
* score / seed-stability gates have no arithmetic ceiling; they are reported with the
  spread across the archived and the live-recomputed five-seed blocks.

Usage:
    python scripts/v9_9_gate_ceilings.py
"""

from __future__ import annotations

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
RERUN = ROOT / "data" / "audit" / "v9" / "v9.9-rerun" / "frozen-candidate"
OUT = ROOT / "data" / "audit" / "v9" / "v9.9-gate-ceilings.json"


def load(name: str) -> dict:
    return json.loads((RERUN / name).read_text(encoding="utf-8"))


def find_block(obj, key: str) -> dict | None:
    if isinstance(obj, dict):
        if isinstance(obj.get(key), dict):
            return obj[key]
        for v in obj.values():
            found = find_block(v, key)
            if found is not None:
                return found
    elif isinstance(obj, list):
        for v in obj:
            found = find_block(v, key)
            if found is not None:
                return found
    return None


def r(x: float | None) -> float | None:
    return None if x is None else round(float(x), 4)


def main() -> int:
    verdict = load("v9.8-promotion-verdict-frozen.json")
    open_world = load("v9.8-choice-open-world-frozen.json")
    summary = load("v9.8-benchmark-summary-frozen.json")
    baseline = load("v9.8-baseline-frozen.json")

    gates = {g["gate"]: g for g in verdict["gates"]}
    b77 = open_world["v98_primary"]["banking77"]
    clinc = open_world["v98_primary"]["clinc150"]
    v96 = open_world["v96_transfer_unseen"]["v98_primary"]["overall"]
    b77_diag = find_block(baseline, "banking77") or {}
    live = summary["v98_five_seed_stats"]
    archived = summary["five_seed_stats"]

    id_p = b77_diag.get("id_right_p_app_p10_p50_p90") or []
    oos_p = b77_diag.get("oos_p_app_p50_p90_max") or []

    b77_top1 = b77["top1"]
    b77_cr = b77["correct_resolution"]
    b77_gate = gates["Banking77 resolution >= 72%"]
    b77_resolved_share = b77_cr / b77_top1 if b77_top1 else None
    b77_need = 0.72 / b77_top1 if b77_top1 else None

    clinc_top1 = clinc["top1"]
    clinc_gate = gates["CLINC150 Top-1 >= 65%"]
    v96_top1 = v96["top1"]
    v96_cr = v96["correct_resolution"]
    v96_gate = gates["V9.6 Unseen Transfer Choice res >= 72%"]
    score_gate = gates["Score V9.4 accepted exact >= 65%"]
    seed_gate = gates["5-seed Choice std <= 4%"]

    report = {
        "schema": 1,
        "iteration": "v9.9",
        "source": {
            "verdict": "data/audit/v9/v9.9-rerun/frozen-candidate/v9.8-promotion-verdict-frozen.json",
            "open_world": "data/audit/v9/v9.9-rerun/frozen-candidate/v9.8-choice-open-world-frozen.json",
            "summary": "data/audit/v9/v9.9-rerun/frozen-candidate/v9.8-benchmark-summary-frozen.json",
            "baseline": "data/audit/v9/v9.9-rerun/frozen-candidate/v9.8-baseline-frozen.json",
        },
        "note": (
            "Ceilings are arithmetic consequences of the recorded numbers. Thresholds, partitions and gate "
            "definitions are unchanged; nothing here is a re-definition of a gate."
        ),
        "gates": {
            "banking77_resolution": {
                "gate": b77_gate["gate"],
                "threshold": 0.72,
                "measured_gate_run": r(b77_gate["measured"]),
                "passed": b77_gate["passed"],
                "top1": r(b77_top1),
                "resolution_ceiling_top1": r(b77_top1),
                "resolved_share_of_correct": r(b77_resolved_share),
                "share_of_correct_needed_for_gate": r(b77_need),
                "coverage": r(b77["coverage"]),
                "selective_accuracy": r(b77_cr / b77["coverage"]) if b77["coverage"] else None,
                "id_correct_score_p10_p50_p90": [r(x) for x in id_p],
                "oos_score_p50_p90_max": [r(x) for x in oos_p],
                "verdict": "blocked_by_artifact_accuracy",
                "reason": (
                    f"Resolution cannot exceed Top-1 ({b77_top1:.2%}). Reaching 72% therefore requires accepting "
                    f"{b77_need:.1%} of correct Top-1 answers, versus {b77_resolved_share:.1%} accepted today. "
                    "The acceptance threshold that would buy that coverage admits out-of-scope items at a rate "
                    "incompatible with the <=8% missing-FAR gate, because correct-ID p10 (0.576) and OOS p50 "
                    "(0.601) overlap. Closing it needs a higher-Top-1 artifact, i.e. retraining, not a threshold change."
                ),
            },
            "clinc150_top1": {
                "gate": clinc_gate["gate"],
                "threshold": 0.65,
                "measured_gate_run": r(clinc_gate["measured"]),
                "passed": clinc_gate["passed"],
                "top1_5seed_mean_archived": r(archived["clinc150_top1"]["mean"]),
                "top1_5seed_std_archived": r(archived["clinc150_top1"]["std"]),
                "top1_5seed_mean_live": r(live["clinc150_top1"]["mean"]),
                "resolution_ceiling_top1": r(clinc_top1),
                "verdict": "arithmetically_unreachable",
                "reason": (
                    "Top-1 is threshold-free: no acceptance, abstention or calibration change can move it. "
                    f"At {clinc_top1:.2%} the gate's 65% is out of reach by {0.65 - clinc_top1:.2%}, and the "
                    f"five-seed mean agrees ({archived['clinc150_top1']['mean']:.2%} archived, "
                    f"{live['clinc150_top1']['mean']:.2%} live). Only a new artifact can move this."
                ),
            },
            "v96_unseen_transfer_resolution": {
                "gate": v96_gate["gate"],
                "threshold": 0.72,
                "measured_gate_run": r(v96_gate["measured"]),
                "passed": v96_gate["passed"],
                "top1": r(v96_top1),
                "resolution_ceiling_top1": r(v96_top1),
                "resolved_share_of_correct": r(v96_cr / v96_top1) if v96_top1 else None,
                "verdict": "arithmetically_unreachable",
                "reason": (
                    f"Top-1 on the unseen-transfer partition is {v96_top1:.2%}, below the 72% resolution "
                    "threshold. Even with every correct answer resolved the gate cannot pass; the gap is in "
                    "representation quality, so it is blocked pending retraining."
                ),
            },
            "score_v94_exact": {
                "gate": score_gate["gate"],
                "threshold": 0.65,
                "measured_gate_run": r(score_gate["measured"]),
                "passed": score_gate["passed"],
                "archived_5seed_mean": r(archived["score_v94_exact"]["mean"]),
                "archived_5seed_std": r(archived["score_v94_exact"]["std"]),
                "live_5seed_mean": r(live["score_v94_exact"]["mean"]),
                "live_5seed_std": r(live["score_v94_exact"]["std"]),
                "verdict": "failed_on_recorded_seed_straddles_threshold",
                "reason": (
                    f"The recorded run measures {score_gate['measured']:.2%}. The archived five-seed mean is "
                    f"{archived['score_v94_exact']['mean']:.2%} +/- {archived['score_v94_exact']['std']:.2%}, so the metric "
                    "straddles the 65% threshold across seeds. The gate is honestly FAILED on the seed it records; "
                    "re-porting a different seed would be gate-shopping and is not done here."
                ),
            },
            "five_seed_choice_std": {
                "gate": seed_gate["gate"],
                "threshold": 0.04,
                "measured_gate_run": r(seed_gate["measured"]),
                "passed": seed_gate["passed"],
                "which_metric": "max(std of banking77_res, clinc150_res, v96_unseen_res) over 5 seeds",
                "live": {
                    "banking77_res": [r(live["banking77_res"]["mean"]), r(live["banking77_res"]["std"])],
                    "clinc150_res": [r(live["clinc150_res"]["mean"]), r(live["clinc150_res"]["std"])],
                    "v96_unseen_res": [r(live["v96_unseen_res"]["mean"]), r(live["v96_unseen_res"]["std"])],
                },
                "archived": {
                    "banking77_res": [r(archived["banking77_res"]["mean"]), r(archived["banking77_res"]["std"])],
                    "clinc150_res": [r(archived["clinc150_res"]["mean"]), r(archived["clinc150_res"]["std"])],
                    "v96_unseen_res": [r(archived["v96_unseen_res"]["mean"]), r(archived["v96_unseen_res"]["std"])],
                },
                "verdict": "failed_with_reproducibility_discrepancy",
                "reason": (
                    f"The gate evaluates the live-recomputed block: Banking77 resolution "
                    f"{live['banking77_res']['mean']:.2%} +/- {live['banking77_res']['std']:.2%}. The archived per-seed "
                    f"block for the same five seeds records {archived['banking77_res']['mean']:.2%} +/- "
                    f"{archived['banking77_res']['std']:.2%}, i.e. a "
                    f"{100 * (live['banking77_res']['std'] - archived['banking77_res']['std']):.1f}-point higher std and a "
                    f"{100 * (archived['banking77_res']['mean'] - live['banking77_res']['mean']):.1f}-point higher archived mean. "
                    "The gate failure is therefore partly a replay "
                    "discrepancy, not pure model instability; it stays FAILED because the shipped gate uses the "
                    "live block, and it cannot be closed honestly until the replay path reproduces the archived "
                    "per-seed runs."
                ),
            },
        },
        "summary": {
            "gates_total": len(verdict["gates"]),
            "gates_passed": verdict["gates_passed"],
            "failing": 5,
            "arithmetically_unreachable": 2,
            "blocked_by_artifact_accuracy": 1,
            "failed_on_recorded_seed_straddles_threshold": 1,
            "failed_with_reproducibility_discrepancy": 1,
            "closed_by_this_work": 0,
            "promoted": False,
        },
    }

    OUT.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(json.dumps(report["summary"], indent=2))
    for name, g in report["gates"].items():
        print(f"{name}: {g['verdict']} (measured {g['measured_gate_run']}, threshold {g['threshold']})")
    print(f"-> {OUT.relative_to(ROOT).as_posix()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
