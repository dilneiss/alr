#!/usr/bin/env python3
"""Capture source-bound, uncached per-item seed evaluations in a new directory."""
from __future__ import annotations

import argparse
import json
import subprocess
import time
from pathlib import Path

from v9_9_3_build_evidence import (
    ROOT, CAND_DIR, SEEDS, SEED_INPUTS, payload_digest, sha,
    source_snapshot, validate_seed_capture, validate_capture_log,
)


def capture_seed(seed: int, binary: Path, directory: Path, workers: int) -> dict:
    if seed not in SEEDS or not 1 <= workers <= 32:
        raise ValueError("Unregistered seed or invalid worker count")
    candidate = CAND_DIR / f"v9_9_3_candidate_seed{seed}.alrsr1"
    reference = ROOT / f"models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed{seed}.alrsr1"
    candidate_sha = sha(candidate)
    if candidate_sha != sha(reference):
        raise ValueError("Frozen candidate differs from its registered predecessor")
    exe_sha, snapshot = sha(binary), source_snapshot()
    inputs = {p: sha(ROOT / p) for p in sorted(SEED_INPUTS)}
    output = directory / f"seed{seed}-eval.json"
    log = directory / f"seed{seed}-process.log"
    if output.exists() or log.exists():
        raise FileExistsError("Refusing to replace a previous capture")
    argv = [str(binary.resolve()), "--eval-model", str(candidate.resolve()),
            "--eval-model-json", "--eval-model-json-cases", "--no-cache",
            "--workers", str(workers)]
    started = time.perf_counter()
    proc = subprocess.run(argv, cwd=ROOT, capture_output=True, encoding="utf-8",
                          errors="strict", timeout=3600)
    with log.open("x", encoding="utf-8") as stream:
        stream.write(json.dumps({"argv": argv, "exit_code": proc.returncode,
                                 "source_snapshot_sha256": snapshot}) + "\n")
        stream.write(proc.stdout + "\n--- stderr ---\n" + proc.stderr)
    if proc.returncode != 0:
        raise RuntimeError(f"Seed {seed} failed with exit {proc.returncode}; see {log}")
    lines = [line.removeprefix("EVAL_MODEL_JSON ") for line in proc.stdout.splitlines()
             if line.startswith("EVAL_MODEL_JSON ")]
    if len(lines) != 1:
        raise ValueError("Expected exactly one evaluator record")
    raw = json.loads(lines[0])
    if "capture" in raw:
        raise ValueError("Unexpected preexisting capture metadata")
    if (source_snapshot() != snapshot or sha(candidate) != candidate_sha
            or sha(reference) != candidate_sha or sha(binary) != exe_sha
            or any(sha(ROOT / p) != h for p, h in inputs.items())):
        raise ValueError("Evaluation input changed")
    raw_hash = payload_digest(raw)
    raw["capture"] = {
        "exit_code": proc.returncode, "candidate_sha256": candidate_sha,
        "executable_sha256": exe_sha, "source_snapshot_sha256": snapshot,
        "dataset_sha256": inputs, "raw_payload_sha256": raw_hash,
        "log_sha256": sha(log), "argv": argv,
        "wall_seconds": time.perf_counter() - started,
    }
    validate_seed_capture(raw, candidate_sha, exe_sha, snapshot, inputs)
    validate_capture_log(raw, log, binary, candidate)
    with output.open("x", encoding="utf-8") as stream:
        json.dump(raw, stream, indent=1, ensure_ascii=False, allow_nan=False)
        stream.write("\n")
    print(f"seed {seed}: captured {raw_hash} in {raw['capture']['wall_seconds']:.2f}s", flush=True)
    return raw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--seeds", type=int, nargs="+", choices=SEEDS, default=SEEDS)
    parser.add_argument("--workers", type=int, default=8)
    args = parser.parse_args()
    if len(set(args.seeds)) != len(args.seeds):
        raise SystemExit("Duplicate seeds")
    args.binary.resolve().relative_to(ROOT.resolve())
    args.output_dir.mkdir(parents=True, exist_ok=False)
    for seed in args.seeds:
        capture_seed(seed, args.binary, args.output_dir, args.workers)


if __name__ == "__main__":
    main()
