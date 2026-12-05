#!/usr/bin/env python3
"""Derive the V9.9.3 mission state from measured evidence, never from prose.

Every objective is written with one consistent unit, the target, the computed
remaining gap, the exact evidence document and its hash, the evaluated candidate,
a registered task state and the next executable experiment. Values that were not
measured stay null: no proxy may fill a mandatory field.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"

STATES = ["PENDING", "IN_PROGRESS", "EXPERIMENT_FAILED", "REGRESSION_FAILED",
          "VALIDATION_PENDING", "BLOCKED", "ACCEPTED"]

# Failure attribution from the five-seed per-case diagnostics, not from opinion.
CATEGORY = {
    "G01": "acceptance_policy_rejects_correct_top1",
    "R01": "applicability_accepts_when_no_valid_candidate",
    "R04": "acceptance_policy_rejects_correct_top1",
    "G02": "representation_ranking_ceiling",
    "G03": "representation_ranking_ceiling",
    "G11": "calibration_policy_variance_across_seeds",
}
NEXT = {
    "G01": "Learn absolute applicability on top of the frozen ranking: accept the 120.6 mean correct-top-1 items currently rejected without admitting missing-set false accepts.",
    "R01": "Train gold-candidate-absent negatives (near-topic, confusable, contradictory) so the missing-set false-accept rate falls from 24% to <=8% at the same operating point.",
    "R04": "Joint constrained calibration: maximise correct resolution subject to FAR<=8% and selective accuracy>=90% on one shared operating point.",
    "G02": "Representation pivot for CLINC150: top-1 ceiling is 54.8% (sd 0.4pp), so threshold work cannot reach 65%. Train a candidate-conditioned reranker or unfreeze the contextual backbone.",
    "G03": "Representation pivot for unseen transfer: top-1 ceiling is 64.6%, so cross-domain training (partial unfreezing, listwise ranking, multilingual alignment) is required.",
    "G11": "Cross-fitted, item-grouped calibration so acceptance-policy variance stops dominating the 10.05pp seed spread.",
}
EVALUATION_BLOCKER = (
    "The committed evaluator emits aggregates only for this suite; per-item gold and "
    "prediction rows do not exist, so the gate stays null until a per-item run is recorded."
)
DECISIONS_BLOCKER = (
    "The governed Decisions path requires an active artifact that passes capability "
    "governance (>=0.80); the evaluated candidates do not. An isolated research evaluator "
    "that loads the experimental artifact without production grants is not yet implemented, "
    "so no Decisions answer was measured."
)


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def remaining_gap(op: str, measured, threshold):
    if measured is None:
        return None
    if op == ">=":
        return max(0.0, round(float(threshold) - float(measured), 6))
    if op == "<=":
        return max(0.0, round(float(measured) - float(threshold), 6))
    return None


def main() -> int:
    contract = json.loads((AUDIT / "acceptance-contract.json").read_text(encoding="utf-8"))
    verification = json.loads((AUDIT / "acceptance-verification.json").read_text(encoding="utf-8"))
    baseline = json.loads((AUDIT / "baseline.json").read_text(encoding="utf-8"))
    diagnostics = json.loads((AUDIT / "five-seed-diagnostics.json").read_text(encoding="utf-8"))
    seed22 = json.loads((AUDIT / "diagnostics/seed22/ranking-ceilings.json").read_text(encoding="utf-8"))
    seed22_attr = json.loads((AUDIT / "diagnostics/seed22/rejection-attribution.json").read_text(encoding="utf-8"))
    inventory = baseline["inventory"]
    candidate = baseline["artifacts"]["candidate"]["sha256"]

    # Baseline = the previous frozen candidate (seed 22) measured by the same
    # analyzer, not a remembered number.
    baseline_spec = {
        "G01": ("banking77", "observed_correct_resolution"),
        "G02": ("clinc150", "top1"),
        "G03": ("v96_unseen_transfer", "observed_correct_resolution"),
        "R01": ("banking77", "observed_missing_far"),
        "R02": ("clinc150", "observed_missing_far"),
    }
    selective_split = {"R04": "banking77", "R05": "clinc150"}

    def baseline_value(gate: str):
        if gate in selective_split:
            counts = seed22_attr["splits"][selective_split[gate]]["counts"]
            return (round(counts["correct_resolution"] / counts["accepted"], 6)
                    if counts["accepted"] else None)
        spec = baseline_spec.get(gate)
        if not spec:
            return None
        split, key = spec
        value = seed22["splits"][split][key]["value"]
        return round(value, 6) if value is not None else None

    objectives = []
    for entry in contract["gates"]:
        gate = entry["id"]
        result = verification["gates"].get(gate, {})
        measured = result.get("measured")
        passed = result.get("passed")
        units = "count" if gate in {"D08", "D09", "D10"} else (
            "percentage_points" if gate == "G11" else "ratio")
        threshold = entry["threshold"]
        if gate == "G11" and measured is not None:
            # Report the stability gate in percentage points, the same unit as its
            # threshold, instead of mixing a fraction with a pp target.
            measured = round(measured * 100, 2)
            threshold = round(float(entry["threshold"]) * 100, 2)
        if gate in {"D06", "D07"}:
            state = "BLOCKED"
            blocker = ("Requires >=300 independently human-reviewed questions with a hashed "
                       "attestation; no independent review is established.")
        elif measured is None:
            state = "PENDING"
            blocker = DECISIONS_BLOCKER if gate.startswith("D") else EVALUATION_BLOCKER
        else:
            state = "ACCEPTED" if passed is True else "EXPERIMENT_FAILED"
            blocker = None
        objectives.append({
            "id": gate,
            "metric": entry["metric"],
            "threshold": threshold,
            "contract_threshold": entry["threshold"],
            "operator": entry["op"],
            "units": units,
            "baseline": baseline_value(gate),
            "current": measured,
            "remaining_gap": remaining_gap(entry["op"], measured, threshold),
            "state": state,
            "evidence_path": f"data/audit/v9/v9.9.3/{entry['source']}",
            "evidence_sha256": inventory.get(entry["source"]),
            "candidate_sha256": candidate if not gate.startswith("D") else None,
            "failure_category": CATEGORY.get(gate) if state == "EXPERIMENT_FAILED" else None,
            "next_experiment": NEXT.get(gate),
            "blocker": blocker,
        })

    engineering_ok = not verification.get("engineering_errors")
    state = {
        "schema": 2,
        "mission": "v9.9.3",
        "status": "IN_PROGRESS",
        "reference_revision": "c3a118bcbdbcd5f87ae19609a3148f028f8d8123",
        "current_candidate_sha256": candidate,
        "source_snapshot_sha256": baseline["source_snapshot"]["sha256"],
        "states": STATES,
        "units": {"ratio": "fraction in [0,1]", "percentage_points": "percentage points",
                  "count": "integer count"},
        "verification_summary": verification.get("summary"),
        "engineering_gate": {
            "passed": engineering_ok,
            "checks": sorted(verification.get("engineering_checks", {})),
            "errors": verification.get("engineering_errors", []),
        },
        "diagnosis": {
            "source": "data/audit/v9/v9.9.3/five-seed-diagnostics.json",
            "sha256": sha(AUDIT / "five-seed-diagnostics.json"),
            "banking77": diagnostics["summary"]["banking77"],
            "clinc150": diagnostics["summary"]["clinc150"],
            "v96_unseen_transfer": diagnostics["summary"]["v96_unseen_transfer"],
            "conclusion": (
                "Banking77 ranking is above target (top-1 72.9%) while correct resolution is "
                "32.7%: the dominant failure is over-abstention (120.6 of 300 correct top-1 "
                "items rejected) combined with a 24% missing-set false-accept rate. CLINC150 "
                "(top-1 54.8%) and unseen transfer (top-1 64.6%) are representation ceilings "
                "that no acceptance policy can cross."
            ),
        },
        "objectives": objectives,
        "promotion_eligible": False,
        "next_action": (
            "Two independent tracks: (1) per-item capture for the NLI/quantity/STS/Score/"
            "forgetting suites so the remaining gates become measurable; (2) an isolated "
            "research Decisions evaluator; (3) an applicability head for Banking77 and a "
            "representation pivot for CLINC150/unseen transfer."
        ),
    }
    out = AUDIT / "mission-state.json"
    out.write_text(json.dumps(state, indent=1) + "\n", encoding="utf-8")
    print(f"wrote {out.relative_to(ROOT).as_posix()}")
    print(f"objectives={len(objectives)} engineering_ok={engineering_ok}")
    print(f"summary={verification.get('summary')}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
