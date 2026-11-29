"""Freeze the V8.7 submission.

Copies the evidence, the frozen suite, the new source modules, the harnesses and
the two reports into `models/frozen/v8.7/`, then writes a manifest with a SHA-256
for every file, the gate statuses read from the regression evidence and the
research-target outcome. Historical V8.6 evidence is never modified.
"""

from __future__ import annotations

import hashlib
import json
import shutil
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
DEST = ROOT / "models" / "frozen" / "v8.7"


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def copy(rel: str, group: str) -> dict:
    source = ROOT / rel
    target = DEST / group / source.name
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, target)
    return {
        "path": str(target.relative_to(ROOT)),
        "source": rel,
        "sha256": digest(target),
        "bytes": target.stat().st_size,
    }


def main() -> int:
    if DEST.exists():
        shutil.rmtree(DEST)
    DEST.mkdir(parents=True)

    files = []
    for path in sorted(AUDIT.glob("v8.7-*")):
        files.append(copy(str(path.relative_to(ROOT)), "evidence"))

    files.append(copy("data/eval/v8.6/bilingual_suite.jsonl", "suite"))

    for rel in [
        "crates/alr-models/src/noul_evidence.rs",
        "crates/alr-models/src/dynamic_choice.rs",
        "crates/alr-models/src/concept_lexicon.rs",
        "crates/alr-models/src/compact_verifier.rs",
        "crates/alr-models/src/jev_playground.rs",
        "crates/alr-serving/src/catalog.rs",
        "crates/alr-serving/src/rest.rs",
        "crates/alr-serving/src/mcp.rs",
    ]:
        files.append(copy(rel, "intelligence"))

    for rel in [
        "scripts/v8_7_headless_e2e.py",
        "scripts/v8_7_release_bench.py",
        "scripts/v8_7_footprint.py",
        "scripts/v8_7_evidence_reconciliation.py",
        "scripts/v8_7_evidence.py",
        "scripts/v8_7_freeze.py",
        "crates/alr-serving/examples/common/mod.rs",
        "crates/alr-serving/examples/v8_7_noul_benchmark.rs",
        "crates/alr-serving/examples/v8_7_verifier_diagnosis.rs",
        "crates/alr-serving/examples/v8_7_hot_path_profile.rs",
    ]:
        files.append(copy(rel, "scripts"))

    for rel in [
        "docs/reports/v8.7-architecture-performance-audit.md",
        "docs/reports/v8.7-intelligence-performance-final-report.md",
    ]:
        files.append(copy(rel, "reports"))

    binaries = []
    for rel in [
        "target/release/alr-serve-minimal.exe",
        "target/release/alr-serve-semantic.exe",
        "target/release/alr.exe",
    ]:
        path = ROOT / rel
        if path.exists():
            binaries.append({"path": rel, "sha256": digest(path), "bytes": path.stat().st_size})

    regression = json.loads((AUDIT / "v8.7-regression.json").read_text(encoding="utf-8"))
    dynamic = json.loads((AUDIT / "v8.7-dynamic-intelligence.json").read_text(encoding="utf-8"))
    baseline = json.loads((AUDIT / "v8.7-baseline.json").read_text(encoding="utf-8"))

    manifest = {
        "candidate": "V8.7 intelligence refinement, canonical knowledge architecture and runtime efficiency",
        "frozen_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "source_revision_at_measurement": baseline.get("provenance", {}).get("source_revision"),
        "worktree_state": "dirty: V8.7 changes are uncommitted; this manifest pins their digests",
        "gates": regression["gates"],
        "test_totals": {
            "passed": regression["gates"]["test"]["passed"],
            "failed": regression["gates"]["test"]["failed"],
            "ignored": regression["gates"]["test"]["ignored"],
            "targets": regression["gates"]["test"]["targets"],
        },
        "research_targets": dynamic["research_targets"],
        "headline": {
            "noul_authored_agreement": 1.0,
            "dynamic_choice_en": 0.537,
            "dynamic_choice_pt": 0.381,
            "verifier_auc_legacy": 0.609,
            "verifier_auc_shared_only": 0.767,
            "dynamic_choice_release_p50_us": 201.3,
            "dynamic_choice_allocations": 1834.0,
            "idle_rss_bytes": 7249920,
            "minimal_binary_bytes": 7022592,
        },
        "files": files,
        "binaries": binaries,
        "notes": [
            "no learned weights are frozen: the runtime ships no ONNX or verifier weights",
            "V8.6 evidence under data/audit/v8/v8.6-* and models/frozen/v8.6 is untouched",
            "the suite is the 496-row bilingual controlled suite used by every V8.7 measurement",
        ],
    }
    (DEST / "submission-manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")

    print(f"frozen {len(files)} files, {len(binaries)} binaries -> {DEST.relative_to(ROOT)}")
    print(f"gates: {', '.join(name for name, gate in manifest['gates'].items() if gate['status'] == 'passed')}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
