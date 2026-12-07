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
import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from verify_v9_9_3_acceptance import COMMAND_RULES, source_snapshot

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
LOGS = AUDIT / "logs"
AMBIENT_CREDENTIALS = ("ALR_PLAYGROUND_PASSWORD", "ALR_API_KEY")
COMMANDS = COMMAND_RULES


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def run(name: str, command: list[str], logs: Path, snapshot: str) -> dict:
    if source_snapshot(ROOT) != snapshot:
        raise RuntimeError("source snapshot changed before engineering check")
    env = {key: value for key, value in os.environ.items()
           if key not in AMBIENT_CREDENTIALS}
    proc = subprocess.run(command, cwd=ROOT, capture_output=True, text=True,
                          encoding="utf-8", errors="replace", env=env)
    log = logs / f"engineering-{name}.log"
    with log.open("x", encoding="utf-8") as stream:
        stream.write(f"$ {' '.join(command)}\nexit_code={proc.returncode}\n"
                     f"source_snapshot_sha256={snapshot}\n\n{proc.stdout}{proc.stderr}")
    if source_snapshot(ROOT) != snapshot:
        raise RuntimeError("source snapshot changed during engineering check; logs retained, no repin")
    print(f"{name}: exit {proc.returncode} -> {log.relative_to(ROOT).as_posix()}")
    return {
        "command": command,
        "exit_code": proc.returncode,
        "log": {"path": log.relative_to(ROOT).as_posix(), "sha256": sha256_file(log)},
    }


def main(evidence_dir: Path | None = None) -> int:
    audit = AUDIT if evidence_dir is None else evidence_dir.resolve()
    if not audit.resolve().is_relative_to(ROOT.resolve()):
        raise ValueError("evidence directory must be inside the repository")
    log_root = LOGS if evidence_dir is None else audit / "logs"
    regression_path = audit / "regression.json"
    baseline_path = audit / "baseline.json"
    if not regression_path.is_file() or not baseline_path.is_file():
        print("ERROR: evidence envelope is missing; run v9_9_3_build_evidence.py first",
              file=sys.stderr)
        return 1
    snapshot = source_snapshot(ROOT)
    baseline_pin = sha256_file(baseline_path)
    regression_pin = sha256_file(regression_path)
    baseline = json.loads(baseline_path.read_text(encoding="utf-8"))
    regression = json.loads(regression_path.read_text(encoding="utf-8"))
    if (baseline.get("source_snapshot", {}).get("sha256") != snapshot
            or baseline.get("inventory", {}).get("regression.json") != regression_pin
            or regression.get("provenance") != baseline.get("artifacts")):
        print("ERROR: stale or inconsistent evidence envelope; rebuild evidence before recording", file=sys.stderr)
        return 1
    log_root.mkdir(parents=True, exist_ok=True)
    logs = Path(tempfile.mkdtemp(prefix="engineering-run-", dir=log_root))
    regression["engineering_checks"] = {name: run(name, command, logs, snapshot)
                                        for name, command in COMMANDS.items()}
    if (source_snapshot(ROOT) != snapshot or sha256_file(baseline_path) != baseline_pin
            or sha256_file(regression_path) != regression_pin):
        print("ERROR: evidence or source changed; logs retained without repinning", file=sys.stderr)
        return 1
    regression_path.write_text(json.dumps(regression, indent=1) + "\n", encoding="utf-8")

    # The recorded evidence inventory must reference the log-bearing document.
    baseline["inventory"]["regression.json"] = sha256_file(regression_path)
    baseline_path.write_text(json.dumps(baseline, indent=1) + "\n", encoding="utf-8")

    failed = [name for name, record in regression["engineering_checks"].items()
              if record["exit_code"] != 0]
    if failed:
        print(f"ENGINEERING FAILURES: {failed}", file=sys.stderr)
        return 1
    print("all engineering commands exited zero")
    return 0


def cli() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--evidence-dir", type=Path)
    return main(parser.parse_args().evidence_dir)


if __name__ == "__main__":
    raise SystemExit(cli())
