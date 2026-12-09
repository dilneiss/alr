#!/usr/bin/env python3
"""Freeze compiled source identities before and after the R91 research build.

Run the repository's mandatory dependency audit before invoking this helper.
It does not change dependencies, promote weights, or alter production defaults.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def sources():
    names = set(git("ls-files", "--cached", "--others", "--exclude-standard", "-z")
                .decode().split("\0"))
    selected = [name for name in names if name and (name.startswith("crates/")
                or name.startswith(".cargo/")
                or name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "rust-toolchain", "build.rs"))]
    return {name: digest(ROOT / name) for name in sorted(selected) if (ROOT / name).is_file()}


def write_new(path, value):
    with path.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(value, stream, sort_keys=True, ensure_ascii=False, allow_nan=False)
        stream.write("\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    output = args.output.resolve()
    if ROOT not in output.parents or "target" not in output.relative_to(ROOT).parts:
        raise ValueError("Build artifacts must remain in the repository target directory")
    output.mkdir(parents=True, exist_ok=False)
    before = sources()
    command = ["cargo", "build", "--profile", "research", "-p", "alr-models",
               "--features", "research-diagnostics", "--example", "native_program_replay", "--locked"]
    freeze = {
        "schema": "ALR-TABLE-NATIVE-BUILD-1", "head": git("rev-parse", "HEAD").decode().strip(),
        "runtime_source_before": before, "command": command,
        "rustc": subprocess.check_output(["rustc", "--version"], cwd=ROOT).decode().strip(),
        "cargo": subprocess.check_output(["cargo", "--version"], cwd=ROOT).decode().strip(),
        "builder_sha256": digest(Path(__file__)), "production_defaults_changed": False,
    }
    write_new(output / "before-build.json", freeze)
    started = time.monotonic()
    with (output / "build.log").open("xb") as log:
        process = subprocess.Popen(command, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT)
        while True:
            try:
                code = process.wait(timeout=30)
                break
            except subprocess.TimeoutExpired:
                print(json.dumps({"status": "building", "elapsed_seconds": round(time.monotonic() - started, 1)}), flush=True)
    after = sources()
    freeze.update(runtime_source_after=after, return_code=code,
                  elapsed_seconds=time.monotonic() - started,
                  build_log_sha256=digest(output / "build.log"))
    source_stable = before == after
    freeze["source_stable"] = source_stable
    if not code:
        suffix = ".exe" if os.name == "nt" else ""
        source = ROOT / "target/research/examples" / ("native_program_replay" + suffix)
        candidate = output / ("native-table" + suffix)
        with source.open("rb") as src, candidate.open("xb") as dest:
            shutil.copyfileobj(src, dest)
        freeze.update(binary=candidate.relative_to(ROOT).as_posix(), binary_sha256=digest(candidate))
    write_new(output / "build.json", freeze)
    print(json.dumps({"return_code": code, "source_stable": source_stable,
                      "binary_sha256": freeze.get("binary_sha256"),
                      "source_files": len(before), "manifest_sha256": digest(output / "build.json")}), flush=True)
    if code or not source_stable:
        raise SystemExit(code or 1)


if __name__ == "__main__":
    main()
