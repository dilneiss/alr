#!/usr/bin/env python3
"""Derive the V9.9.3 promotion verdict from executed verification output.

The verdict consumes `acceptance-verification.json` and the five-seed diagnostics.
It never invents a number: a gate without a measurement is reported as unmeasured
and keeps `passed = null`. Promotion requires every gate plus engineering.
"""
from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    contract = json.loads((AUDIT / "acceptance-contract.json").read_text(encoding="utf-8"))
    verification = json.loads((AUDIT / "acceptance-verification.json").read_text(encoding="utf-8"))
    baseline = json.loads((AUDIT / "baseline.json").read_text(encoding="utf-8"))
    diagnostics = json.loads((AUDIT / "five-seed-diagnostics.json").read_text(encoding="utf-8"))
    thresholds = {entry["id"]: entry for entry in contract["gates"]}

    measured, failed, unmeasured, blocked = {}, [], [], {}
    for gate, result in verification["gates"].items():
        entry = thresholds[gate]
        if result.get("measured") is None:
            if gate in {"D06", "D07"}:
                blocked[gate] = "requires >=300 independently human-reviewed questions"
            else:
                unmeasured.append(gate)
            continue
        measured[gate] = {
            "value": result["measured"],
            "operator": entry["op"],
            "threshold": entry["threshold"],
            "passed": result["passed"],
            "numerator": result.get("numerator"),
            "denominator": result.get("denominator"),
        }
        if result["passed"] is not True:
            failed.append(gate)

    engineering_ok = not verification.get("engineering_errors")
    promoted = bool(verification.get("passed")) and engineering_ok and not failed and not unmeasured

    verdict = {
        "schema": 1,
        "round": "v9.9.3",
        "stage": "promotion_verdict",
        "promoted": promoted,
        "status": "promoted" if promoted else "incomplete_not_promoted",
        "locked_candidate": baseline["artifacts"]["candidate"],
        "source_snapshot_sha256": baseline["source_snapshot"]["sha256"],
        "measured_from_real_per_item_data": measured,
        "failed_gates": failed,
        "unmeasured_gates": unmeasured,
        "blocked_gates": blocked,
        "engineering_gate": {
            "passed": engineering_ok,
            "checks": verification.get("engineering_checks", {}),
            "errors": verification.get("engineering_errors", []),
        },
        "diagnosis": {
            "source": "data/audit/v9/v9.9.3/five-seed-diagnostics.json",
            "sha256": sha(AUDIT / "five-seed-diagnostics.json"),
            "summary": diagnostics["summary"],
        },
        "blockers": [
            "Banking77: ranking is above target but the acceptance policy rejects 40% of "
            "correct top-1 items while accepting 24% of missing-candidate sets.",
            "CLINC150 and unseen transfer: top-1 ceilings (54.8% / 64.6%) are below their "
            "gates, so threshold adjustment cannot pass them.",
            "NLI, quantity, STS, Score-coverage and forgetting suites emit aggregates only; "
            "their gates remain null until per-item capture is recorded.",
            "The governed Decisions path needs a qualified artifact; no isolated research "
            "evaluator exists yet, so D01-D05/D08-D10 are unmeasured.",
            "D06/D07 require independent human review that is not established.",
        ],
        "note": "Derived from acceptance-verification.json; no gate value is fabricated.",
    }
    out = AUDIT / "promotion-verdict.json"
    out.write_text(json.dumps(verdict, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {out.relative_to(ROOT).as_posix()}")
    print(f"promoted={promoted} measured={len(measured)} failed={len(failed)} "
          f"unmeasured={len(unmeasured)} blocked={len(blocked)} engineering_ok={engineering_ok}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
