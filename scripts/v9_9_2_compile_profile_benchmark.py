#!/usr/bin/env python3
"""ALR V9.9.2 Compilation Profile Benchmark.

Compares build profiles for the Rust workspace:
  * existing full-LTO release (profile.release)
  * ThinLTO (lto = "thin")
  * no LTO (lto = false)
  * different codegen-unit counts
  * incremental compilation
  * sccache where compatible

Uses ISOLATED target directories under data/cache/v9.9.2-compile-bench/ so the
shared workspace target/ is NEVER deleted or touched. Storage budget is bounded
(keeps only the N most recent build dirs, prunes older ones).

Measures clean builds, incremental builds and evaluator throughput independently.
The evaluator (v9_8_full_eval example of alr-serving) is built under EVERY
tested profile, never assumed to come from another profile.

Writes data/audit/v9/v9.9.2/compilation-profile-comparison.json.

Usage:
  .venv-gpu\Scripts\python.exe scripts\v9_9_2_compile_profile_benchmark.py
"""
from __future__ import annotations

import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CARGO = shutil.which("cargo") or str(ROOT / ".cargo" / "bin" / "cargo.exe")
AUDIT_DIR = ROOT / "data" / "audit" / "v9" / "v9.9.2"
OUT = AUDIT_DIR / "compilation-profile-comparison.json"

# Isolated benchmark target dirs (never the shared workspace target/).
BENCH_ROOT = ROOT / "data" / "cache" / "v9.9.2-compile-bench"
BENCH_ROOT.mkdir(parents=True, exist_ok=True)

MAX_KEEP_DIRS = 4  # bounded storage budget
STORAGE_BUDGET_BYTES = 8 * 1024 * 1024 * 1024  # 8 GiB cap for bench dirs

# A representative crate that exercises the decisions evaluator path.
EVAL_BIN = "v9_8_full_eval"
EVAL_CRATE = "alr-serving"
EVAL_EXAMPLE = EVAL_BIN

# Profile variants to benchmark. Each is (name, cargo flags, env overrides).
VARIANTS = [
    ("release-full-lto", ["--release"], {}),
    ("research", ["--profile", "research"], {}),
    ("release-thinlto-codegen16", ["--release", "-C", "lto=thin", "-C", "codegen-units=16"], {}),
    ("release-nolto-codegen16", ["--release", "-C", "lto=false", "-C", "codegen-units=16"], {}),
    ("release-nolto-codegen1", ["--release", "-C", "lto=false", "-C", "codegen-units=1"], {}),
]


def _bench_dir(name: str) -> Path:
    return BENCH_ROOT / f"target-{name}"


def _prune_old_dirs() -> None:
    """Keep storage bounded: remove oldest bench target dirs beyond budget."""
    dirs = sorted(
        [d for d in BENCH_ROOT.iterdir() if d.is_dir() and d.name.startswith("target-")],
        key=lambda d: d.stat().st_mtime_ns,
    )
    while len(dirs) > MAX_KEEP_DIRS:
        old = dirs.pop(0)
        shutil.rmtree(old, ignore_errors=True)
    # Also prune by total size if over budget.
    total = sum(f.stat().st_size for d in BENCH_ROOT.iterdir() if d.is_dir() for f in d.rglob("*") if f.is_file())
    if total > STORAGE_BUDGET_BYTES:
        for d in dirs:
            shutil.rmtree(d, ignore_errors=True)
            total = sum(f.stat().st_size for d in BENCH_ROOT.iterdir() if d.is_dir() for f in d.rglob("*") if f.is_file())
            if total <= STORAGE_BUDGET_BYTES:
                break


def cargo(*args: str, env: dict | None = None, cwd: Path = ROOT, target_dir: Path | None = None) -> subprocess.CompletedProcess:
    full_env = dict(os.environ)
    if env:
        full_env.update(env)
    cmd = [CARGO, *args]
    if target_dir is not None:
        cmd = [CARGO, "--target-dir", str(target_dir), *args[1:]] if args[0] == "--target-dir" else [CARGO, "--target-dir", str(target_dir), *args]
    return subprocess.run(cmd, cwd=str(cwd), capture_output=True, text=True, env=full_env)


def time_build(name: str, flags: list[str], env: dict, target_dir: Path) -> dict:
    t0 = time.perf_counter()
    result = cargo("build", *flags, env=env, target_dir=target_dir)
    t1 = time.perf_counter()
    return {
        "name": name,
        "flags": flags,
        "target_dir": str(target_dir.relative_to(ROOT)),
        "ok": result.returncode == 0,
        "build_seconds": round(t1 - t0, 3),
        "stderr_tail": result.stderr[-500:] if result.returncode != 0 else "",
    }


def time_incremental(name: str, flags: list[str], env: dict, target_dir: Path) -> dict:
    """Touch one file, rebuild, measure incremental cost."""
    touch_file = ROOT / "crates" / "alr-core" / "src" / "lib.rs"
    if not touch_file.exists():
        touch_file = ROOT / "crates" / "alr-serving" / "src" / "lib.rs"
    before = touch_file.stat().st_mtime_ns
    os.utime(touch_file, None)
    t0 = time.perf_counter()
    result = cargo("build", *flags, env=env, target_dir=target_dir)
    t1 = time.perf_counter()
    return {
        "name": name,
        "flags": flags,
        "kind": "incremental",
        "target_dir": str(target_dir.relative_to(ROOT)),
        "ok": result.returncode == 0,
        "incremental_seconds": round(t1 - t0, 3),
        "stderr_tail": result.stderr[-500:] if result.returncode != 0 else "",
    }


def build_evaluator(flags: list[str], env: dict, target_dir: Path) -> dict:
    """Build the evaluator example under this exact profile. Returns binary path + build result."""
    build = cargo("build", *flags, "--example", EVAL_EXAMPLE, env=env, target_dir=target_dir)
    ext = ".exe" if os.name == "nt" else ""
    bin_path = target_dir / "examples" / f"{EVAL_EXAMPLE}{ext}"
    return {
        "ok": build.returncode == 0,
        "build_seconds": None,
        "binary": str(bin_path.relative_to(ROOT)) if bin_path.exists() else None,
        "binary_exists": bin_path.exists(),
        "stderr_tail": build.stderr[-500:] if build.returncode != 0 else "",
    }


def run_evaluator_throughput(bin_rel: str) -> dict:
    """Run the built evaluator binary once and measure wall time."""
    bin_path = ROOT / bin_rel
    if not bin_path.exists():
        return {"available": False, "note": f"{bin_path} not built"}
    t0 = time.perf_counter()
    result = subprocess.run([str(bin_path)], capture_output=True, text=True)
    t1 = time.perf_counter()
    return {
        "available": True,
        "binary": bin_rel,
        "ok": result.returncode == 0,
        "eval_seconds": round(t1 - t0, 3),
        "stdout_tail": result.stdout[-300:],
        "stderr_tail": result.stderr[-300:],
    }


def sccache_available() -> bool:
    return shutil.which("sccache") is not None


def main() -> int:
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)
    _prune_old_dirs()

    results: list[dict] = []
    evaluator_results: list[dict] = []

    # 1. Clean builds per variant, each into its OWN isolated target dir.
    for name, flags, env in VARIANTS:
        td = _bench_dir(name)
        results.append(time_build(name, flags, env, td))

    # 2. Build the evaluator under every tested profile (in its own target dir).
    for name, flags, env in VARIANTS:
        td = _bench_dir(name)
        ev = build_evaluator(flags, env, td)
        ev["profile"] = name
        evaluator_results.append(ev)

    # 3. Throughput of the evaluator built with the full-LTO release (best-known prod profile).
    release_ev = next((e for e in evaluator_results if e["profile"] == "release-full-lto" and e["binary_exists"]), None)
    throughput = run_evaluator_throughput(release_ev["binary"]) if release_ev else {"available": False, "note": "release-full-lto evaluator not built"}

    # 4. Incremental build on top of the last successful variant (its own dir).
    last = next((r for r in reversed(results) if r["ok"]), None)
    if last:
        td = _bench_dir(last["name"])
        results.append(time_incremental(last["name"], last["flags"], last.get("env", {}), td))

    # 5. sccache variant (only if installed).
    if sccache_available():
        env = {"RUSTC_WRAPPER": "sccache"}
        td = _bench_dir("release-full-lto-sccache")
        results.append(time_build("release-full-lto-sccache", ["--release"], env, td))
        results.append(time_incremental("release-full-lto-sccache-inc", ["--release"], env, td))

    _prune_old_dirs()

    report = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "compilation_profile_comparison",
        "toolchain": subprocess.run([CARGO, "--version"], capture_output=True, text=True).stdout.strip(),
        "target_dir": str((ROOT / "target").relative_to(ROOT)),
        "bench_target_root": str(BENCH_ROOT.relative_to(ROOT)),
        "variants": results,
        "evaluator_builds": evaluator_results,
        "evaluator_throughput": throughput,
        "sccache_available": sccache_available(),
        "recommendation": None,
    }

    # Recommendation: fastest clean build that still passes, preferring research for dev and release for prod.
    ok_variants = [r for r in results if r.get("ok") and r.get("kind") != "incremental"]
    if ok_variants:
        fastest = min(ok_variants, key=lambda r: r["build_seconds"])
        report["recommendation"] = {
            "fastest_clean_build": fastest["name"],
            "build_seconds": fastest["build_seconds"],
            "note": "Use `research` for development; `release` for final production qualification.",
        }

    OUT.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
