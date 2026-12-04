#!/usr/bin/env python3
"""Regenerate `data/audit/v9/v9.9-consolidated-evidence.json` without drifting.

The index lists every executed V9.9 measurement with its SHA-256 so a reader can
detect drift. It was previously maintained by hand, which is how a hash list rots:
adding a measurement or regenerating one left stale digests behind.

This script recomputes every digest from disk, appends any registered measurement
that is not yet listed, and never lists itself. It asserts that each path exists
and is readable; a missing artifact is an error, not a silent omission.

Usage:
    python scripts/write_v9_9_evidence_index.py
    python scripts/write_v9_9_evidence_index.py --check   # drift check, writes nothing
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INDEX = ROOT / "data" / "audit" / "v9" / "v9.9-consolidated-evidence.json"

# Measurements that must appear in the index. Order is presentation order.
REQUIRED_MEASUREMENTS = (
    ("data/audit/v9/v9.9-citation-grounding.json", "citation_grounding_precision"),
    ("data/audit/v9/v9.9-citation-precision-at-scale.json", "citation_polarity_precision_at_scale"),
    ("data/audit/v9/v9.9-decisions-corpus.json", "decisions_corpus_manifest"),
    ("data/audit/v9/v9.9-gate-ceilings.json", "promotion_gate_ceilings"),
    ("data/audit/v9/v9.9-five-seed.json", "five_seed_stability"),
    ("data/audit/v9/v9.9-metric-definitions.json", "metric_definitions"),
    ("data/audit/v9/v9.9-corpus-identities.json", "corpus_identities"),
    ("data/audit/v9/v9.9-frozen-candidates.json", "frozen_candidates_read_only_integrity"),
    ("data/audit/v9/v9.9-cpu-only-runtime-proof.json", "cpu_only_runtime_proof"),
    ("data/audit/v9/v9.9-resource-consumption.json", "resource_consumption"),
    ("data/audit/v9/v9.9-production-readiness.json", "production_readiness"),
    ("data/audit/v9/v9.9-privacy-audit.json", "privacy_audit"),
    ("data/audit/v9/v9.9-sealed-final-audit.json", "sealed_final_audit"),
    ("data/audit/v9/v9.9-evidence-reconciliation.json", "claim_ledger"),
    # V9.9.1: evidence-relation attribution and its held-out partition.
    ("data/audit/v9/v9.9.1/citation-grounding.json", "citation_grounding_shipped_examples"),
    ("data/audit/v9/v9.9.1/citation-precision-baseline.json", "citation_polarity_regression_baseline"),
    ("data/audit/v9/v9.9.1/citation-precision-after.json", "citation_polarity_regression_after"),
    ("data/audit/v9/v9.9.1/citation-precision-heldout.json", "citation_polarity_heldout_authored"),
    ("data/eval/decisions/v9_9_1/manifest.json", "heldout_corpus_manifest"),
    ("data/audit/v9/v9.9.1/promotion-verdict.json", "promotion_verdict"),
    ("data/audit/v9/v9.9.1/telemetry.json", "development_telemetry"),
)


def digest(path: Path) -> tuple[str, int]:
    if not path.is_file():
        raise SystemExit(f"missing artifact: {path.relative_to(ROOT).as_posix()}")
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest(), path.stat().st_size


def entry(rel: str, kind: str) -> dict:
    sha, size = digest(ROOT / rel)
    return {"path": rel, "sha256": sha, "bytes": size, "schema": 1, "kind": kind}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true", help="report drift without writing")
    args = ap.parse_args()

    index = json.loads(INDEX.read_text(encoding="utf-8"))

    existing = {m["path"]: m for m in index["measurements"]}
    for path, kind in REQUIRED_MEASUREMENTS:
        if path not in existing:
            existing[path] = {"path": path, "kind": kind}
        elif existing[path].get("kind") in (None, "", "measurement") and kind != "measurement":
            existing[path]["kind"] = kind
        elif existing[path].get("kind") != kind and existing[path]["kind"] == "measurement":
            existing[path]["kind"] = kind

    order = [p for p, _ in REQUIRED_MEASUREMENTS]
    order += [p for p in existing if p not in order]
    measurements = []
    for path in order:
        kind = existing[path].get("kind") or "measurement"
        measurements.append(entry(path, kind))
    index["measurements"] = measurements

    for section in ("rerun_artifacts", "logs"):
        refreshed = []
        for item in index[section]:
            sha, size = digest(ROOT / item["path"])
            refreshed.append({"path": item["path"], "sha256": sha, "bytes": size})
        index[section] = refreshed

    verdict_path = index["promotion_verdict"]["artifact"]
    verdict = json.loads((ROOT / verdict_path).read_text(encoding="utf-8"))
    index["promotion_verdict"].update(
        {
            "gates_passed": verdict.get("gates_passed"),
            "gates_total": verdict.get("gates_total"),
            "verdict": verdict.get("verdict"),
            "promoted": bool(verdict.get("promoted")),
        }
    )
    index["reconciliation_verdict"] = "NO-GO" if not index["promotion_verdict"]["promoted"] else "GO"

    rendered = json.dumps(index, indent=2) + "\n"
    current = INDEX.read_text(encoding="utf-8")
    if args.check:
        if rendered != current:
            print("index drift detected: re-run without --check", file=sys.stderr)
            return 1
        print(f"index clean: {len(index['measurements'])} measurements, "
              f"{len(index['rerun_artifacts'])} rerun artifacts, {len(index['logs'])} logs")
        return 0

    INDEX.write_text(rendered, encoding="utf-8", newline="\n")
    print(f"index written: {len(index['measurements'])} measurements, "
          f"{len(index['rerun_artifacts'])} rerun artifacts, {len(index['logs'])} logs")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
