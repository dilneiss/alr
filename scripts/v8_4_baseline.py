#!/usr/bin/env python3
"""Record the exact V8.4 starting snapshot.

The baseline is deliberately byte-level: source files, frozen artifacts and the
installed semantic models are hashed so a later measurement can be tied to the
exact inputs it started from. Nothing is downloaded or modified.

Usage:
    python scripts/v8_4_baseline.py
"""

from __future__ import annotations

import hashlib
import json
import os
import platform
import shutil
import subprocess
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data/audit/v8/v8.4-baseline.json"

SOURCE_FILES = [
    "crates/alr-models/src/knowledge_artifact.rs",
    "crates/alr-models/src/compression.rs",
    "crates/alr-models/src/compression_v2.rs",
    "crates/alr-models/src/classifiers.rs",
    "crates/alr-models/src/open_world.rs",
    "crates/alr-models/src/intent_representation.rs",
    "crates/alr-semantic/src/encoder.rs",
    "crates/alr-semantic/src/entailment.rs",
    "crates/alr-semantic/src/store.rs",
    "crates/alr-semantic/src/manifest.rs",
    "crates/alr-serving/src/artifacts.rs",
    "crates/alr-serving/src/decision.rs",
    "crates/alr-serving/src/knowledge.rs",
    "crates/alr-serving/src/semantic.rs",
    "crates/alr-serving/src/config.rs",
    "crates/alr-serving/src/auth.rs",
    "crates/alr-serving/src/rest.rs",
    "crates/alr-serving/src/mcp.rs",
    "crates/alr-serving/src/server.rs",
    "crates/alr-serve/src/main.rs",
]

SEMANTIC_MODELS = [
    "models/semantic/e5-small",
    "models/semantic/mdeberta-mnli",
    "models/semantic/minilmv2-l6-mnli",
]

FROZEN_GLOBS = [
    "models/frozen/v8.3/submission-manifest.json",
    "models/calibration/manifest.json",
]


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def file_entry(path: Path) -> dict:
    return {
        "path": path.relative_to(ROOT).as_posix(),
        "bytes": path.stat().st_size,
        "sha256": sha256(path),
    }


def git(*args: str) -> str:
    try:
        out = subprocess.run(
            ["git", *args],
            cwd=ROOT,
            capture_output=True,
            check=True,
            text=True,
        )
        return out.stdout.strip()
    except (subprocess.CalledProcessError, FileNotFoundError):
        return "unavailable"


def tool_version(command: list[str]) -> str:
    try:
        out = subprocess.run(command, capture_output=True, text=True, check=True)
        return out.stdout.strip().splitlines()[0]
    except (subprocess.CalledProcessError, FileNotFoundError):
        return "unavailable"


def directory_entry(path: Path) -> dict:
    files = []
    if path.exists():
        for item in sorted(path.iterdir()):
            if item.is_file() and not item.name.endswith(".part"):
                files.append(file_entry(item))
    return {
        "path": path.relative_to(ROOT).as_posix(),
        "bytes": sum(f["bytes"] for f in files),
        "files": files,
    }


def claims_from_reports() -> dict:
    """Reference numbers as reported. They are *not* re-measured here."""
    return {
        "v8.3": {
            "minimal_executable_bytes": 5_037_056,
            "minimal_dependencies": 98,
            "workspace_tests": {"passed": 720, "failed": 0, "ignored": 1, "targets": 126},
            "banking77_unified_int8_bytes": 2_249_508,
            "clinc150_unified_int8_bytes": 6_172_795,
            "banking77_natural_far": 0.120,
            "banking77_selective_accuracy": 0.911,
            "banking77_coverage": 0.901,
            "clinc150_int8_natural_far": 0.060,
            "clinc150_int8_selective_accuracy": 0.959,
            "clinc150_int8_coverage": 0.790,
            "clinc150_int4_selective_accuracy": 0.965,
            "clinc150_int4_coverage": 0.759,
            "frozen_candidates": 10,
            "headless_steps": {"passed": 22, "total": 22},
            "source_revision": "4b576ecb06174f15b4e2c25fe890bfcb92167855",
            "prior_reported_revision": "78052cc61f8f53aa820ea63d2bdc921ca7eb77da",
        },
        "v7_semantic": {
            "e5_escalation_p50_ms": 12.01,
            "peak_semantic_process_rss_bytes_approx": 1_090_000_000,
            "encoder_avoidance": 0.7269,
            "source": "docs/reports/v7-semantic-reliability.md and the V8.4 mission brief",
        },
    }


def main() -> int:
    semantic = [directory_entry(ROOT / rel) for rel in SEMANTIC_MODELS]
    e5 = next((m for m in semantic if m["path"].endswith("e5-small")), None)
    source = []
    for rel in SOURCE_FILES:
        path = ROOT / rel
        if path.exists():
            source.append(file_entry(path))

    frozen = []
    for rel in FROZEN_GLOBS:
        path = ROOT / rel
        if path.exists():
            frozen.append(file_entry(path))
    candidates = ROOT / "models/frozen/v8.3/candidates"
    if candidates.exists():
        for path in sorted(candidates.glob("*.alrka")):
            frozen.append(file_entry(path))

    report = {
        "schema": 1,
        "round": "v8.4",
        "generated_at": datetime.now(timezone.utc).isoformat(),
        "generated_by": "scripts/v8_4_baseline.py",
        "git": {
            "head": git("rev-parse", "HEAD"),
            "branch": git("rev-parse", "--abbrev-ref", "HEAD"),
            "dirty_paths": [
                line
                for line in git("status", "--porcelain").splitlines()
                if line.strip()
            ],
            "recent_commits": git("log", "--oneline", "-5").splitlines(),
        },
        "workspace_snapshot": {
            "source_files": source,
            "frozen_artifacts": frozen,
            "source_file_count": len(source),
            "artifact_count": len(frozen),
        },
        "environment": {
            "os": platform.platform(),
            "arch": platform.machine(),
            "python": platform.python_version(),
            "logical_cpus": os.cpu_count(),
            "rustc": tool_version(["rustc", "--version"]),
            "cargo": tool_version(["cargo", "--version"]),
            "node": tool_version(["node", "--version"]),
            "docker": tool_version(["docker", "--version"]),
            "cargo_fuzz": tool_version(["cargo", "fuzz", "--version"]),
            "git_bash": shutil.which("bash"),
        },
        "semantic_models": semantic,
        "e5_small": {
            "present": bool(e5),
            "bytes": e5["bytes"] if e5 else 0,
            "model_bytes": next(
                (f["bytes"] for f in (e5["files"] if e5 else []) if f["path"].endswith("model.onnx")),
                0,
            ),
        },
        "reported_reference": claims_from_reports(),
        "notes": [
            "Model weights under models/semantic/*/model.onnx are gitignored; they are evidence inputs, not repository content.",
            "Historical V7 weights are absent from the repository and remain unavailable, not reconstructed.",
            "This file measures the starting snapshot only; it does not validate the reported V8.3/V7 numbers.",
        ],
    }

    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({
        "out": OUT.relative_to(ROOT).as_posix(),
        "head": report["git"]["head"],
        "dirty_paths": len(report["git"]["dirty_paths"]),
        "source_files": len(source),
        "artifacts": len(frozen),
        "e5_bytes": report["e5_small"]["bytes"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
