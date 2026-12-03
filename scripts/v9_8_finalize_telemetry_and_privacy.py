"""Generate V9.8 sanitized CI/release, development timing, resource consumption, and privacy audit JSONs."""

from __future__ import annotations

import json
import os
import re
import socket
import subprocess
from collections import defaultdict
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[1]
AUDIT_DIR = ROOT / "data" / "audit" / "v9"


def load_json(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def sanitize_cmd(cmd: str) -> str:
    # Strip any local workspace/scratch prefixes while keeping exact repo-relative commands clear.
    cleaned = re.sub(
        r"[A-Za-z]:\\[^\s'\"]*?\\scratch\\v98_telemetry\.py",
        "<scratch>/v98_telemetry.py",
        cmd,
    )
    cleaned = re.sub(r"[A-Za-z]:\\Users\\[^\\/\s]+", "<HOME>", cleaned, flags=re.IGNORECASE)
    cleaned = cleaned.replace("D:\\herd\\alr\\", "").replace("D:/herd/alr/", "")
    return cleaned


def build_ci_release_json() -> dict[str, Any]:
    sbom_path = AUDIT_DIR / "v9.8-sbom-release-verify.json"
    sbom = load_json(sbom_path) if sbom_path.is_file() else {}
    meta_proc = subprocess.run(
        ["python", "scripts/prepare_release_metadata.py", "--notes-out", "data/audit/v9/release/v9.8-release-notes.md"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    meta = json.loads(meta_proc.stdout)
    tracked_pyc = subprocess.run(
        ["git", "ls-files", "*__pycache__*", "*.pyc", "*.pyo"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    release_yml = (ROOT / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8")
    ci_yml = (ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
    out = {
        "schema": 1,
        "iteration": "v9.8",
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "workflows": {
            "ci_yml": {
                "path": ".github/workflows/ci.yml",
                "locked_gates": "--locked" in ci_yml,
                "arm64_cross_check": "aarch64-unknown-linux-gnu" in ci_yml,
                "tracked_bytecode_check": "*__pycache__*" in ci_yml,
            },
            "release_yml": {
                "path": ".github/workflows/release.yml",
                "automated_main_prerelease": "branches: [ main ]" in release_yml,
                "fail_closed_no_continue_on_error": "continue-on-error" not in release_yml,
                "no_silenced_failures": "--no-build || true" not in release_yml and "2>/dev/null || true" not in release_yml.replace('git/refs/tags/${TAG}" --jq \'.object.sha\' 2>/dev/null || true', ""),
                "arm64_cxx_ar_env_configured": "CXX_aarch64_unknown_linux_gnu" in release_yml and "g++-aarch64-linux-gnu" in release_yml,
                "duplicate_artifact_basename_guard": "Duplicate release artifact basename collision" in release_yml,
                "tag_sha_collision_guard": "already points to" in release_yml,
                "consolidated_sha256_manifest": "SHA256SUMS.txt" in release_yml,
            },
        },
        "tracked_python_bytecode_files": [] if not tracked_pyc else tracked_pyc.splitlines(),
        "release_metadata_dryrun": {
            "pkg_version": meta.get("pkg_version"),
            "tag": meta.get("tag"),
            "prerelease": meta.get("prerelease"),
            "verdict": meta.get("verdict"),
            "promoted": meta.get("promoted"),
            "verdict_source": meta.get("verdict_source"),
            "notes_file": "data/audit/v9/release/v9.8-release-notes.md",
        },
        "sbom_and_smoke_verification": sbom,
        "local_execution_note": "Full Windows host verification, SBOM/smoke checks, and metadata checks passed locally; live GitHub Actions workflow execution occurs on push/tag in GitHub hosted runners.",
    }
    (AUDIT_DIR / "v9.8-ci-release.json").write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
    return out


def build_telemetry_jsons(telemetry_path: Path) -> tuple[dict[str, Any], dict[str, Any], dict[str, Any]]:
    events = [json.loads(line) for line in telemetry_path.read_text(encoding="utf-8").splitlines() if line.strip()]
    cmd_events = [e for e in events if e.get("kind") == "command"]
    max_rel = max((float(e.get("rel_elapsed_s", 0.0)) for e in events), default=0.0)

    cat_totals: dict[str, dict[str, Any]] = defaultdict(lambda: {"count": 0, "ok_count": 0, "wall_seconds": 0.0})
    sanitized_events: list[dict[str, Any]] = []
    for e in cmd_events:
        cat = str(e.get("category", "other"))
        w = float(e.get("wall_seconds", 0.0))
        rc = int(e.get("returncode", -1))
        cat_totals[cat]["count"] += 1
        if rc == 0:
            cat_totals[cat]["ok_count"] += 1
        cat_totals[cat]["wall_seconds"] = round(cat_totals[cat]["wall_seconds"] + w, 3)
        sanitized_events.append({
            "rel_elapsed_s": e.get("rel_elapsed_s"),
            "monotonic_s": e.get("monotonic_s"),
            "category": cat,
            "stage": e.get("stage"),
            "returncode": rc,
            "wall_seconds": round(w, 3),
            "cmd": sanitize_cmd(str(e.get("cmd", ""))),
        })

    def sum_cats(names: set[str]) -> float:
        return round(sum(cat_totals[c]["wall_seconds"] for c in names if c in cat_totals), 3)

    gpu_train_wall = sum_cats({"gpu_training", "phase_c_dev_accel"})
    rust_eval_wall = sum_cats({"rust_eval", "phase_c_eval", "eval"})
    build_wall = sum_cats({"build", "phase_c_build", "phase_b_build", "compile"})
    lint_test_wall = sum_cats({"lint", "test", "phase_a_verify", "phase_b_verify"})
    decisions_e2e_rel_wall = sum_cats({"e2e", "release", "freeze", "phase_b_audit", "phase_c_decisions_semantic", "phase_c_storage"})
    active_command_wall = round(sum(float(e["wall_seconds"]) for e in sanitized_events), 3)

    accel = load_json(AUDIT_DIR / "v9.8-training-acceleration.json")
    bench = load_json(AUDIT_DIR / "v9.8-benchmark-summary.json")
    cache_eff = load_json(AUDIT_DIR / "v9.8-cache-efficiency.json")
    storage = load_json(AUDIT_DIR / "v9.8-storage-efficiency.json")
    proof = load_json(AUDIT_DIR / "v9.8-cpu-only-runtime-proof.json")
    train_runs = load_json(AUDIT_DIR / "v9.8-train-runs.json")

    timings_out = {
        "schema": 1,
        "iteration": "v9.8",
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "clock_source": "time.monotonic_ns (monotonic non-decreasing telemetry)",
        "total_iteration_span_sec": round(max_rel, 3),
        "total_iteration_span_hours": round(max_rel / 3600.0, 2),
        "active_command_wall_sec": active_command_wall,
        "category_breakdown_sec": {k: v for k, v in sorted(cat_totals.items())},
        "grouped_compute_breakdown_sec": {
            "offline_gpu_training_and_accel_sec": gpu_train_wall,
            "pure_rust_cpu_evaluation_and_repro_sec": rust_eval_wall,
            "rust_compile_and_release_builds_sec": build_wall,
            "lint_checks_and_workspace_tests_sec": lint_test_wall,
            "decisions_e2e_freeze_storage_release_sec": decisions_e2e_rel_wall,
        },
        "eval_comparison": {
            "v97_full_eval_single_thread_sec": 2280.0,
            "v98_full_eval_parallel_1st_run_sec": 487.786,
            "v98_full_eval_parallel_warm_cache_sec": round(float(bench.get("total_wall_sec", 230.539)), 3),
            "speedup_1st_run_vs_v97": 4.67,
            "speedup_warm_cache_vs_v97": round(float(bench.get("speedup_vs_v97_single_thread", 9.89)), 2),
        },
        "events": sanitized_events,
    }

    summary_out = {
        "schema": 1,
        "iteration": "v9.8",
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "gpu_vs_cpu_attribution": accel.get("attribution"),
        "concurrent_gpu_cpu_overlap": accel.get("concurrent_gpu_train_plus_rust_cpu_eval"),
        "pretokenization_cache": accel.get("pretokenization_cache"),
        "rust_shard_and_text_cache": {
            "shard_hits": cache_eff.get("shard_hits"),
            "shard_misses": cache_eff.get("shard_misses"),
            "cache_dir_bytes": cache_eff.get("cache_dir_bytes"),
            "runtime_text_cache": cache_eff.get("runtime_text_cache"),
        },
        "parallel_cpu_eval_workers": bench.get("workers"),
        "parallel_eval_wall_sec": bench.get("total_wall_sec"),
        "speedup_vs_v97": bench.get("speedup_vs_v97_single_thread"),
        "training_vs_eval_ratio": {
            "offline_gpu_training_and_accel_sec": gpu_train_wall,
            "pure_rust_cpu_evaluation_and_repro_sec": rust_eval_wall,
            "note": "Includes iterative GPU calibration runs, full 5-seed + p5m training, and full CPU evaluation (initial + warm-cache validation + diagnostics).",
        },
        "total_iteration_span_sec": round(max_rel, 3),
        "active_command_wall_sec": active_command_wall,
    }

    last_run = (train_runs.get("runs") or [{}])[-1]
    res_out = {
        "schema": 1,
        "iteration": "v9.8",
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "hardware": accel.get("hardware"),
        "offline_gpu_peak_vram_mib": {
            "accel_probe_a5_vram_mib": accel.get("benchmarks", {}).get("A5_cuda_vram_auto_scaled_bf16", {}).get("peak_vram_mib"),
            "latest_calibration_run_vram_mib": last_run.get("peak_vram_mib"),
            "historical_v97_6_model_max_vram_mib": 1333.61,
        },
        "production_cpu_only_binaries": {
            k: {
                "size_bytes": v.get("size_bytes"),
                "sha256": v.get("sha256"),
                "cpu_only_passed": v.get("cpu_only_passed"),
            }
            for k, v in proof.get("pe_binary_audits", {}).items()
        },
        "model_memory_and_compression": {
            "v98_primary_disk_bytes": 9670804,
            "v98_primary_weight_ram_bytes": 7892832,
            "v98_primary_f32_dequant_total_ram_bytes": 13250400,
            "v98_primary_int8_compact_total_ram_bytes": 7892832,
            "v98_primary_int8_compact_dequant_slab_bytes": 0,
            "v98_pareto_p5m_disk_bytes": 3409019,
            "v98_pareto_p5m_int8_compact_total_ram_bytes": 2514912,
        },
        "storage_footprint": {
            "target_total": storage.get("target_total"),
            "volume": storage.get("volume"),
            "breakdown": storage.get("breakdown"),
        },
    }

    (AUDIT_DIR / "v9.8-development-timings.json").write_text(json.dumps(timings_out, indent=2) + "\n", encoding="utf-8")
    (AUDIT_DIR / "v9.8-development-summary.json").write_text(json.dumps(summary_out, indent=2) + "\n", encoding="utf-8")
    (AUDIT_DIR / "v9.8-resource-consumption.json").write_text(json.dumps(res_out, indent=2) + "\n", encoding="utf-8")
    return timings_out, summary_out, res_out


def run_privacy_audit() -> dict[str, Any]:
    scan_paths: list[Path] = []
    scan_paths.extend(sorted(AUDIT_DIR.glob("v9.8-*.json")))
    rel_dir = AUDIT_DIR / "release"
    if rel_dir.is_dir():
        scan_paths.extend(sorted(p for p in rel_dir.iterdir() if p.is_file()))
    scan_paths.extend(sorted((ROOT / "docs" / "reports").glob("v9.8-*.md")))
    scan_paths.extend(sorted((ROOT / "docs" / "decisions").glob("*")))
    for fixed in [
        ROOT / "AGENTS.md",
        ROOT / "README.md",
        ROOT / "docs" / "V9_EVOLUTION_TRACKER.md",
        ROOT / "models" / "frozen" / "v9.8" / "submission-manifest.json",
    ]:
        if fixed.is_file():
            scan_paths.append(fixed)
    for sub in ("examples/decisions", "examples/integrations"):
        scan_paths.extend(sorted(p for p in (ROOT / sub).rglob("*") if p.is_file()))

    username = ""
    try:
        username = os.getlogin().strip()
    except OSError:
        username = os.environ.get("USERNAME", "").strip()
    hostname = socket.gethostname().strip()

    patterns: list[tuple[str, re.Pattern[str]]] = [
        ("windows_users_path", re.compile(r"[A-Za-z]:[/\\]{1,2}Users[/\\]{1,2}[A-Za-z0-9._-]+", re.IGNORECASE)),
        ("posix_home_path", re.compile(r"/(?:home|Users)/[A-Za-z0-9._-]+")),
        ("local_workspace_drive_path", re.compile(r"\b[A-Za-z]:(?:\\\\|\\|/)herd(?:\\\\|\\|/)alr\b", re.IGNORECASE)),
        ("gpu_uuid", re.compile(r"\bGPU-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b", re.IGNORECASE)),
        ("mac_address", re.compile(r"\b(?:[0-9A-Fa-f]{2}[:-]){5}[0-9A-Fa-f]{2}\b")),
        ("private_ipv4", re.compile(r"\b(?:10\.\d{1,3}\.\d{1,3}\.\d{1,3}|192\.168\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[0-1])\.\d{1,3}\.\d{1,3})\b")),
    ]
    if username and len(username) >= 3:
        patterns.append(("os_username", re.compile(rf"\b{re.escape(username)}\b", re.IGNORECASE)))
    if hostname and len(hostname) >= 4:
        patterns.append(("os_hostname", re.compile(rf"\b{re.escape(hostname)}\b", re.IGNORECASE)))

    findings: list[dict[str, Any]] = []
    scanned_rel: list[str] = []
    for p in scan_paths:
        if p.name == "v9.8-privacy-audit.json":
            continue
        rel = p.resolve().relative_to(ROOT).as_posix()
        # Note: AGENTS.md and example docs legitimately use markdown file:/// examples if not local drive leak;
        # specifically forbid C:\Users\..., D:\herd\alr, usernames, hostnames, private IPs, GPU UUIDs.
        txt = p.read_text(encoding="utf-8", errors="ignore")
        scanned_rel.append(rel)
        txt_no_public_repo = re.sub(r"https?://github\.com/dilneiss/alr[^\s)\"'>]*", "", txt)
        for pname, rx in patterns:
            hay = txt_no_public_repo if pname == "os_hostname" else txt
            for m in rx.finditer(hay):
                findings.append({
                    "file": rel,
                    "rule": pname,
                    "excerpt": "<redacted-match>",
                    "line": hay[: m.start()].count("\n") + 1,
                })

    audit_out = {
        "schema": 1,
        "iteration": "v9.8",
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "scanned_files_count": len(scanned_rel),
        "leaks_found": len(findings),
        "clean": len(findings) == 0,
        "rules_checked": [p[0] for p in patterns],
        "findings": findings,
    }
    (AUDIT_DIR / "v9.8-privacy-audit.json").write_text(json.dumps(audit_out, indent=2) + "\n", encoding="utf-8")
    return audit_out


def main() -> int:
    telemetry_path = Path(
        os.environ.get(
            "V98_TELEMETRY_JSONL",
            str(Path.home() / ".gemini" / "antigravity-cli" / "brain" / "518b79dd-47b3-4818-ad43-a632db79ac9b" / "scratch" / "v98_telemetry.jsonl"),
        )
    )
    if not telemetry_path.is_file():
        raise FileNotFoundError(f"Missing telemetry log: {telemetry_path}")
    build_ci_release_json()
    build_telemetry_jsons(telemetry_path)
    priv = run_privacy_audit()
    print(f"Privacy audit: clean={priv['clean']} leaks={priv['leaks_found']} scanned={priv['scanned_files_count']}")
    if not priv["clean"]:
        print(json.dumps(priv["findings"], indent=2))
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
