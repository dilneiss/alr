#!/usr/bin/env python3
"""ALR V9.9.2 Compilation Profile Benchmark.

Compares build profiles for the Rust workspace:
  * existing full-LTO release (profile.release)
  * ThinLTO (lto = "thin")
  * no LTO (lto = false)
  * different codegen-unit counts
  * incremental compilation
  * sccache where compatible

Measures compilation duration and (separately) evaluator throughput jointly
via the existing V9.8 full-eval example binary when available.

Writes data/audit/v9/v9.9.2/compilation-profile-comparison.json.

Usage:
  .venv-gpu\Scripts\python.exe scripts\v9_9_2_compile_profile_benchmark.py
"""

from __future__ import annotations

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
TARGET = ROOT / "target"

# Profile variants to benchmark. Each is (name, cargo flags, env overrides).
VARIANTS = [
    ("release-full-lto", ["--release"], {}),
    ("research", ["--profile", "research"], {}),
    ("release-thinlto-codegen16", ["--release", "-C", "lto=thin", "-C", "codegen-units=16"], {}),
    ("release-nolto-codegen16", ["--release", "-C", "lto=false", "-C", "codegen-units=16"], {}),
    ("release-nolto-codegen1", ["--release", "-C", "lto=false", "-C", "codegen-units=1"], {}),
]

# A representative crate that exercises the decisions evaluator path.
EVAL_BIN = "v9_8_full_eval"
EVAL_CRATE = "alr-serving"


def cargo(*args: str, env: dict | None = None, cwd: Path = ROOT) -> subprocess.CompletedProcess:
    full_env = dict(os.environ)
    if env:
        full_env.update(env)
    return subprocess.run([CARGO, *args], cwd=str(cwd), capture_output=True, text=True, env=full_env)


def clean_target() -> None:
    if TARGET.exists():
        shutil.rmtree(TARGET, ignore_errors=True)


def time_build(name: str, flags: list[str], env: dict, clean: bool) -> dict:
    if clean:
        clean_target()
    t0 = time.perf_counter()
    result = cargo("build", *flags, env=env)
    t1 = time.perf_counter()
    return {
        "name": name,
        "flags": flags,
        "clean": clean,
        "ok": result.returncode == 0,
        "build_seconds": round(t1 - t0, 3),
        "stderr_tail": result.stderr[-500:] if result.returncode != 0 else "",
    }


def time_incremental(name: str, flags: list[str], env: dict) -> dict:
    """Touch one file, rebuild, measure incremental cost."""
    # Touch the lib.rs of alr-core (a dependency of everything).
    touch_file = ROOT / "crates" / "alr-core" / "src" / "lib.rs"
    if not touch_file.exists():
        touch_file = ROOT / "crates" / "alr-serving" / "src" / "lib.rs"
    before = touch_file.stat().st_mtime_ns
    os.utime(touch_file, None)
    t0 = time.perf_counter()
    result = cargo("build", *flags, env=env)
    t1 = time.perf_counter()
    return {
        "name": name,
        "kind": "incremental",
        "ok": result.returncode == 0,
        "incremental_seconds": round(t1 - t0, 3),
    }


def eval_throughput() -> dict:
    """Run the existing V9.8 full-eval example binary once if it exists."""
    bin_path = TARGET / "release" / "examples" / f"{EVAL_BIN}.exe"
    if not bin_path.exists():
        return {"available": False, "note": f"{bin_path} not built"}
    t0 = time.perf_counter()
    result = subprocess.run([str(bin_path)], capture_output=True, text=True)
    t1 = time.perf_counter()
    return {
        "available": True,
        "binary": str(bin_path),
        "ok": result.returncode == 0,
        "eval_seconds": round(t1 - t0, 3),
        "stdout_tail": result.stdout[-300:],
    }


def sccache_available() -> bool:
    return shutil.which("sccache") is not None


def main() -> int:
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)
    results: list[dict] = []

    # 1. Clean builds per variant.
    for name, flags, env in VARIANTS:
        results.append(time_build(name, flags, env, clean=True))

    # 2. Incremental build on top of the last successful variant.
    last = next((r for r in reversed(results) if r["ok"]), None)
    if last:
        results.append(time_incremental(last["name"], last["flags"], last.get("env", {})))

    # 3. sccache variant (only if installed).
    if sccache_available():
        env = {"RUSTC_WRAPPER": "sccache"}
        results.append(time_build("release-full-lto-sccache", ["--release"], env, clean=True))
        results.append(time_incremental("release-full-lto-sccache-inc", ["--release"], env))

    # 4. Evaluator throughput with the release binary (built in variant 1).
    throughput = eval_throughput()

    report = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "compilation_profile_comparison",
        "toolchain": subprocess.run([CARGO, "--version"], capture_output=True, text=True).stdout.strip(),
        "target_dir": str(TARGET),
        "variants": results,
        "evaluator_throughput": throughput,
        "sccache_available": sccache_available(),
        "recommendation": None,
    }

    # Recommendation: fastest clean build that still passes, preferring research
    # for development and release for production qualification.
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
