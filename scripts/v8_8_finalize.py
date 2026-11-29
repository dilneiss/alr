"""Close V8.8: compaction decision, Docker status, evidence manifest and freeze."""

from __future__ import annotations

import hashlib
import json
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
STAMP = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())

COMMANDS = {
    "v8.8-baseline.json": "python scripts/v8_8_evidence.py",
    "v8.8-threat-model.json": "python scripts/v8_8_evidence.py",
    "v8.8-authorization-security.json": "python scripts/v8_8_authorization.py",
    "v8.8-protocol-hardening.json": "python scripts/v8_8_protocol.py",
    "v8.8-dependency-security.json": "python scripts/v8_8_evidence.py (cargo audit / cargo deny logs)",
    "v8.8-fuzzing.json": "cargo run --release --locked -p alr-models --example v8_8_mutation -- --iterations 20000",
    "v8.8-generation-consistency.json": "python scripts/v8_8_generation_consistency.py",
    "v8.8-background-compaction.json": "python scripts/v8_8_finalize.py",
    "v8.8-crash-recovery.json": "python scripts/v8_8_recovery.py",
    "v8.8-backup-restore.json": "python scripts/v8_8_recovery.py",
    "v8.8-sustained-performance.json": "python scripts/v8_8_sustained.py --mode matrix --seconds 10",
    "v8.8-capacity.json": "python scripts/v8_8_sustained.py --mode capacity --seconds 10",
    "v8.8-sustained-repetitions.json": "python scripts/v8_8_sustained.py --mode repetitions --seconds 10",
    "v8.8-repetitions.log": "python scripts/v8_8_sustained.py --mode repetitions --seconds 10",
    "v8.8-soak.json": "python scripts/v8_8_sustained.py --mode soak --soak-seconds 600",
    "v8.8-resource-limits.json": "python scripts/v8_8_evidence.py",
    "v8.8-startup.json": "python scripts/v8_8_startup.py",
    "v8.8-docker.json": "python scripts/v8_8_finalize.py (from v8.8-platform-verification.json)",
    "v8.8-platform-verification.json": "python scripts/v8_8_platform.py",
    "v8.8-production-e2e.json": "python scripts/v8_8_production_e2e.py",
    "v8.8-regression.json": "python scripts/v8_8_evidence.py (from the gate logs)",
}


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    compaction = {
        "generated_at": STAMP,
        "status": "deliberately_not_implemented",
        "decision": ("synchronous compaction remains on the promotion path. The concurrent "
                     "variant was not implemented because no test can currently prove that an "
                     "older compacted snapshot cannot overwrite a newer generation, and the "
                     "instruction is explicit: do not trade consistency for latency."),
        "v8_1_reference": "about 43 ms of synchronous compaction at 10,000 skills (measured in V8.1)",
        "remeasured_in_v8_8": False,
        "prerequisites_not_yet_met": [
            "immutable snapshot handle with a monotonic generation",
            "compare-and-swap publication that rejects older snapshots",
            "tombstone and delta preservation across concurrent revocation",
            "bounded worker, bounded queue, cancellation and shutdown integration",
            "memory amplification measurement at 10k and 100k skills",
        ],
        "safety_properties_kept": [
            "revocation removes the skill from the served projection before the response is committed",
            "a generation bump invalidates the versioned decision cache",
            "no background task publishes a skill projection today",
        ],
        "evidence": "docs/reports/v8.8-production-hardening-final-report.md section 8",
        "limitations": ["no p99 or throughput claim is made about compaction"],
    }
    (AUDIT / "v8.8-background-compaction.json").write_text(json.dumps(compaction, indent=2),
                                                           encoding="utf-8")

    platform = json.loads((AUDIT / "v8.8-platform-verification.json").read_text(encoding="utf-8"))
    docker = {
        "generated_at": STAMP,
        "status": "blocked",
        "evidence": "data/audit/v8/v8.8-platform-verification.json",
        "daemon": platform["docker"]["daemon"],
        "templates": [
            {"file": "deploy/docker-compose.headless.yml", "status": "unverified",
             "reason": "no Docker daemon; image was never built or started"},
            {"file": "deploy/alr-serve.service", "status": "unverified",
             "reason": "no Linux host; systemd-analyze verify was not executed"},
            {"file": "deploy/env.example", "status": "reference only",
             "reason": "documentation, not executed"},
        ],
        "design_review": {
            "multi_stage_build": "present in deploy/Dockerfile.headless (inherited from V8.2)",
            "non_root": "USER directive present",
            "secrets": "no credentials in templates; env.example uses placeholders",
            "writable_data": "explicit named volume",
            "healthcheck": "GET /health, readiness via /readyz",
            "shutdown": "STOPSIGNAL SIGTERM; ALR_SHUTDOWN_GRACE_MS bounded",
        },
        "claim": "Docker support is NOT verified in V8.8.",
    }
    (AUDIT / "v8.8-docker.json").write_text(json.dumps(docker, indent=2), encoding="utf-8")

    revision = subprocess.run(["git", "rev-parse", "HEAD"], capture_output=True, text=True,
                              cwd=str(ROOT)).stdout.strip()
    status = subprocess.run(["git", "status", "--porcelain"], capture_output=True, text=True,
                            cwd=str(ROOT)).stdout.strip()
    files = {}
    for path in sorted(AUDIT.glob("v8.8-*")):
        if path.suffix in (".json", ".log", ".err"):
            files[path.name] = {"sha256": sha(path), "bytes": path.stat().st_size,
                                "command": COMMANDS.get(path.name, "recorded inside the artifact")}
    binaries = {}
    for name in ("alr-serve.exe", "alr-serve-minimal.exe", "alr-serve-semantic.exe", "alr.exe"):
        path = ROOT / "target" / "release" / name
        if path.exists():
            binaries[name] = {"sha256": sha(path), "bytes": path.stat().st_size}

    manifest = {
        "generated_at": STAMP,
        "source_revision": revision,
        "worktree_dirty": bool(status),
        "worktree_paths": len(status.splitlines()),
        "toolchain": "rustc 1.98.1 (48a229cea 2026-09-01), cargo 1.98.1",
        "host": platform["host"],
        "binaries": binaries,
        "evidence": files,
        "not_overwritten": "historical V8.1-V8.7 evidence under data/audit/v8/ is untouched",
    }
    (AUDIT / "v8.8-evidence-manifest.json").write_text(json.dumps(manifest, indent=2),
                                                       encoding="utf-8")

    frozen = ROOT / "models" / "frozen" / "v8.8"
    frozen.mkdir(parents=True, exist_ok=True)
    regression = json.loads((AUDIT / "v8.8-regression.json").read_text(encoding="utf-8"))
    freeze = {
        "release": "v8.8",
        "generated_at": STAMP,
        "source_revision": revision,
        "binaries": binaries,
        "gates": regression["gates"],
        "evidence_manifest": {"file": "data/audit/v8/v8.8-evidence-manifest.json",
                             "sha256": sha(AUDIT / "v8.8-evidence-manifest.json")},
        "reports": {name: sha(ROOT / "docs" / "reports" / name)
                    for name in ("v8.8-production-readiness-audit.md",
                                 "v8.8-production-hardening-final-report.md")
                    if (ROOT / "docs" / "reports" / name).exists()},
        "blocked_gates": ["docker", "linux x86_64 execution", "linux arm64 execution",
                          "macos arm64", "coverage-guided fuzzing", "1 h / 6 h / 24 h soak",
                          "OS-enforced memory limits", "semantic profile with verified weights"],
    }
    (frozen / "MANIFEST.json").write_text(json.dumps(freeze, indent=2), encoding="utf-8")
    print(f"manifest {len(files)} files, {len(binaries)} binaries; frozen at models/frozen/v8.8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
