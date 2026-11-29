"""Produce data/audit/v8/v8.3-baseline.json from the working tree.

Records the exact source snapshot, the artifact-format inventory as it exists
before V8.3, hashes of the files the audit relies on, a sample of the frozen
artifacts already in the repository, the pre-fix security findings and the
development dataset inventory. Nothing under `final_test` / `sealed_final` is read.
"""

import glob
import hashlib
import json
import os
import subprocess


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def record(path):
    return {
        "path": path.replace(os.sep, "/"),
        "bytes": os.path.getsize(path),
        "sha256": sha256_file(path),
    }


def git(*args):
    return subprocess.run(["git", *args], capture_output=True, text=True).stdout.strip()


SOURCES = [
    "crates/alr-models/src/compression.rs",
    "crates/alr-models/src/compression_v2.rs",
    "crates/alr-models/src/open_world.rs",
    "crates/alr-models/src/calibration.rs",
    "crates/alr-models/src/frozen_candidate.rs",
    "crates/alr-models/src/compiled_store.rs",
    "crates/alr-serving/src/knowledge.rs",
    "crates/alr-serving/src/decision.rs",
    "crates/alr-serving/src/auth.rs",
]

ARTIFACT_GLOBS = [
    "models/frozen/v5/artifacts/*",
    "models/frozen/v5/calibrators/*",
    "models/frozen/v6/compression/*",
    "models/frozen/v6/candidates/*",
    "models/frozen/v6/calibration/*",
]

FORMATS = [
    {
        "name": "ALRCS1",
        "implementation": "alr-models/src/compression.rs",
        "persists": ["vocabulary", "quantized weights", "class labels", "bias", "idf"],
        "contains_calibration": False,
        "contains_rejection": False,
        "runtime_reachable": False,
        "notes": "Compressed sparse classifier with a binary v1 encoding; used by frozen V6/V7 candidates and the evaluator, never loaded by alr-serve.",
    },
    {
        "name": "ALRCS2",
        "implementation": "alr-models/src/compression_v2.rs",
        "persists": [
            "vocabulary blob",
            "row-quantized int8/int4 weights",
            "row scales",
            "class labels",
            "bias",
            "idf",
        ],
        "contains_calibration": False,
        "contains_rejection": False,
        "runtime_reachable": False,
        "notes": "Binary v3 plus trailing SHA-256. Tamper-detecting, closed-world only: no background head, no rejection thresholds, no provenance, no capability declaration.",
    },
    {
        "name": "SparseLinearClassifier",
        "implementation": "alr-models/src/classifiers.rs",
        "persists": ["full vocabulary", "f32 weights", "class labels", "idf"],
        "contains_calibration": False,
        "contains_rejection": "partial (background label rows if trained with BG_LABEL)",
        "runtime_reachable": True,
        "notes": "Serialized inside CompiledSkill artifacts and frozen candidates. Uncompressed, 15-56 MB class of artifact.",
    },
    {
        "name": "CompiledSkill",
        "implementation": "alr-models/src/compiled_store.rs",
        "persists": [
            "tokens/weights",
            "held-out checks",
            "lifecycle state",
            "artifact_sha256",
            "risk policy",
        ],
        "contains_calibration": False,
        "contains_rejection": True,
        "runtime_reachable": True,
        "notes": "The only learned format the headless runtime loads today. Carries positive and negative prototype evidence, but no calibrated confidence and no background rejection model.",
    },
    {
        "name": "OpenWorldLayeredSparse / OW-V3",
        "implementation": "alr-models/src/open_world.rs",
        "persists": [
            "background subcluster centroids",
            "positive/negative centroids",
            "per-intent OvR bank",
            "layered gate thresholds",
            "revoked intents",
        ],
        "contains_calibration": True,
        "contains_rejection": True,
        "runtime_reachable": False,
        "notes": "Exists only as a frozen-evaluator candidate type. Never loaded by alr-serve. This is the capability a unified artifact has to carry.",
    },
    {
        "name": "Calibrator / CalibrationRuntime",
        "implementation": "alr-models/src/calibration.rs, alr-models/src/decision_runtime.rs",
        "persists": ["temperature/platt/isotonic/beta parameters", "ECE/NLL", "fit split", "dataset sha"],
        "contains_calibration": True,
        "contains_rejection": False,
        "runtime_reachable": True,
        "notes": "Loaded from models/calibration by primitive name only. Not bound to a classifier hash, so a calibrator can be paired with a model it was not fitted on.",
    },
    {
        "name": "OrdinalScorePredictor",
        "implementation": "alr-models/src/nlp/noul_predicates.rs (see alr-models/src/noul_predicates.rs)",
        "persists": ["cumulative heads"],
        "contains_calibration": True,
        "contains_rejection": False,
        "runtime_reachable": True,
        "notes": "Score primitive. Out of scope for a classifier knowledge artifact.",
    },
]


def main():
    artifacts = []
    for pattern in ARTIFACT_GLOBS:
        for path in sorted(glob.glob(pattern))[:8]:
            artifacts.append(record(path))

    payload = {
        "meta": {
            "generated_by": "scripts/v8_3_baseline.py",
            "reproduction": "python scripts/v8_3_baseline.py",
            "git_revision": git("rev-parse", "HEAD"),
            "worktree_snapshot": git("rev-parse", "--short", "HEAD"),
            "worktree_dirty": bool(git("status", "--porcelain")),
            "toolchain": subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip(),
            "hardware": {"os": "windows", "arch": "x86_64", "logical_cpus": os.cpu_count()},
            "reported_v8_2_baseline": {
                "windows_headless_minimal_bytes": 4399104,
                "workspace_tests": {"passed": 702, "failed": 0, "ignored": 1, "targets": 125},
                "note": "Numbers come from the committed data/audit/v8/v8.2-*.json evidence, not from this run.",
            },
        },
        "format_inventory": FORMATS,
        "audited_sources": [record(path) for path in SOURCES],
        "existing_artifacts_sample": artifacts,
        "security_findings_pre_fix": [
            {
                "id": "SEC-V83-1",
                "severity": "high",
                "summary": "Actor identity is caller-supplied (x-alr-actor) and not bound to the API key, so one key holder can propose as A and approve as B.",
                "evidence": "alr-serving/src/auth.rs requested_actor(); promotion compares actor strings only",
                "status": "confirmed_by_inspection_and_reproduction_test",
            },
            {
                "id": "SEC-V83-2",
                "severity": "medium",
                "summary": "One shared key holds every management permission; inference, proposal, validation, promotion and revocation are not separable.",
                "status": "confirmed_by_inspection",
            },
            {
                "id": "SEC-V83-3",
                "severity": "medium",
                "summary": "Validation metrics are recomputed by the engine from checks recorded at proposal time (not forgeable), but any key holder can act as the independent validator.",
                "evidence": "knowledge.rs validate() recomputes metrics via measure(); identity is unverified",
                "status": "confirmed_by_inspection",
            },
            {
                "id": "SEC-V83-4",
                "severity": "low",
                "summary": "Tenant selection is bound to process configuration (positive), but no multi-principal model exists, so per-operator tenant authorization cannot be expressed.",
                "status": "confirmed_by_inspection",
            },
        ],
        "dataset_inventory": {
            "banking77": {
                "partition_lines": {"train": 6967, "calibration": 1464, "validation": 1572},
                "classes": 77,
                "oos_in_dev_export": False,
                "source_revision": "57ec275d8078af65b7731c2a98be812d844a6d6b",
            },
            "clinc150": {
                "partition_lines": {"train": 15100, "calibration": 1550, "validation": 1550},
                "classes": 150,
                "oos_in_dev_export": True,
                "source_revision": "828f8093932c8fe6ca7936c3d2e52903b1c523de",
            },
        },
        "limitations": [
            "No final_test or sealed_final partition was read.",
            "The V7 compression run that produced the 88.55%/90.53% table did not commit its trained weights, so those exact numbers cannot be re-scored; V8.3 retrains and persists its own candidates.",
        ],
    }

    out = "data/audit/v8/v8.3-baseline.json"
    with open(out, "w", encoding="utf-8") as handle:
        json.dump(payload, handle, indent=1)
    print(f"wrote {out} ({os.path.getsize(out)} bytes) at {payload['meta']['git_revision'][:8]}")


if __name__ == "__main__":
    main()
