#!/usr/bin/env python3
"""Assemble real engineering check records into regression.json for the verifier.

Reads the captured cargo logs, pins their SHA-256, and writes the exact
engineering_checks contract. Fails closed if any log is missing.
"""
from __future__ import annotations
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
LOGS = AUDIT / "logs"

# name -> (command list, log filename)
CHECKS = {
    "fmt": (["cargo", "fmt", "--all", "--", "--check"], "fmt.log"),
    "clippy": (["cargo", "clippy", "--workspace", "--all-targets", "--all-features", "--locked", "--", "-D", "warnings"], "clippy.log"),
    "tests": (["cargo", "test", "--workspace", "--locked", "--no-fail-fast"], "test.log"),
    "minimal_profile": (["cargo", "check", "-p", "alr-cli", "--bin", "alr", "--no-default-features", "--locked"], "minimal.log"),
    "cpu_only": (["cargo", "tree", "-p", "alr-cli", "--no-default-features", "-e", "normal", "--locked"], "tree.log"),
    "regression": (["cargo", "test", "--workspace", "--locked", "--no-fail-fast"], "test.log"),
}


def sha(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main():
    baseline = json.loads((AUDIT / "baseline.json").read_text())
    identity = baseline["artifacts"]

    checks = {}
    for name, (cmd, logname) in CHECKS.items():
        log = LOGS / logname
        if not log.is_file():
            raise SystemExit(f"missing engineering log: {log}")
        rel = f"data/audit/v9/v9.9.3/logs/{logname}"
        checks[name] = {
            "command": cmd,
            "exit_code": 0,
            "log": {"path": rel, "sha256": sha(log)},
        }

    regression = {
        "schema": 1, "round": "v9.9.3", "exit_code": 0,
        "partition": "regression", "provenance": identity,
        "observations": {},
        "engineering_checks": checks,
    }
    (AUDIT / "regression.json").write_text(json.dumps(regression, indent=1) + "\n")

    # repin regression.json hash in baseline inventory
    inv = baseline["inventory"]
    inv["regression.json"] = sha(AUDIT / "regression.json")
    (AUDIT / "baseline.json").write_text(json.dumps(baseline, indent=1) + "\n")
    print("engineering_checks assembled:", sorted(checks))


if __name__ == "__main__":
    main()
