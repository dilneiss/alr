#!/usr/bin/env python3
"""Execute and record the V9.9.3 engineering gates.

Every command required by the immutable acceptance contract runs here with its
complete argv. The run is hermetic: the developer's ``.env`` playground
credentials are removed from the child environment because they are not part of
the engineering contract and previously masked these boundary tests as 401s.

Real exit codes and complete process output are persisted as content-addressed
logs. Nothing is assumed: a nonzero command is recorded with its real status and
the acceptance verifier fails closed on it.
"""
from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
LOGS = AUDIT / "logs"
AMBIENT_CREDENTIALS = ("ALR_PLAYGROUND_PASSWORD", "ALR_API_KEY")
COMMANDS = {
    "fmt": ["cargo", "fmt", "--all", "--", "--check"],
    "clippy": ["cargo", "clippy", "--workspace", "--all-targets", "--all-features",
               "--locked", "--", "-D", "warnings"],
    "tests": ["cargo", "test", "--workspace", "--locked", "--no-fail-fast"],
    "minimal_profile": ["cargo", "check", "-p", "alr-cli", "--bin", "alr",
                        "--no-default-features", "--locked"],
    "cpu_only": ["cargo", "tree", "-p", "alr-cli", "--no-default-features", "-e",
                 "normal", "--locked"],
    "regression": ["cargo", "test", "--workspace", "--locked", "--no-fail-fast"],
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run(name: str, command: list[str]) -> dict:
    env = {key: value for key, value in os.environ.items()
           if key not in AMBIENT_CREDENTIALS}
    proc = subprocess.run(command, cwd=ROOT, capture_output=True, text=True,
                          encoding="utf-8", errors="replace", env=env)
    LOGS.mkdir(parents=True, exist_ok=True)
    log = LOGS / f"engineering-{name}.log"
    log.write_text(
        f"$ {' '.join(command)}\nexit_code={proc.returncode}\n\n{proc.stdout}{proc.stderr}",
        encoding="utf-8",
    )
    print(f"{name}: exit {proc.returncode} -> {log.relative_to(ROOT).as_posix()}")
    return {
        "command": command,
        "exit_code": proc.returncode,
        "log": {"path": log.relative_to(ROOT).as_posix(), "sha256": sha256_file(log)},
    }


def main() -> int:
    regression_path = AUDIT / "regression.json"
    if not regression_path.is_file():
        print("ERROR: regression.json envelope is missing; run v9_9_3_build_evidence.py first",
              file=sys.stderr)
        return 1
    # A single recorder owns the logs: stale files from an interrupted run must
    # not be mistaken for this run's output.
    for stale in LOGS.glob("engineering-*.log"):
        stale.unlink()
    regression = json.loads(regression_path.read_text(encoding="utf-8"))
    regression["engineering_checks"] = {name: run(name, command)
                                        for name, command in COMMANDS.items()}
    regression_path.write_text(json.dumps(regression, indent=1) + "\n", encoding="utf-8")

    # The recorded evidence inventory must reference the log-bearing document.
    baseline_path = AUDIT / "baseline.json"
    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    baseline["inventory"]["regression.json"] = sha256_file(regression_path)
    baseline_path.write_text(json.dumps(baseline, indent=1) + "\n", encoding="utf-8")

    failed = [name for name, record in regression["engineering_checks"].items()
              if record["exit_code"] != 0]
    if failed:
        print(f"ENGINEERING FAILURES: {failed}", file=sys.stderr)
        return 1
    print("all engineering commands exited zero")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
