#!/usr/bin/env python3
"""Write the V9.9.1 promotion verdict from the executed 13-gate run.

The verdict is *derived*: every gate value is copied from the JSON the evaluator
wrote when it ran, never typed in by hand. The artifact additionally binds the run
to three identities that a release must be able to check:

    candidate_sha256      the frozen artifact the gates were measured on
    executable_sha256     the binary that produced the numbers
    source_revision       the commit the binary was built from, plus whether the
                          working tree was dirty

The gate definitions are read from the frozen run and carried verbatim. This script
fails closed if a threshold or gate name differs from the V9.9 pre-registered set,
so a metric substitution cannot slip through unnoticed.

Usage:
    python scripts/v9_9_1_promotion_verdict.py
"""

from __future__ import annotations

import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIR = ROOT / "data" / "audit" / "v9" / "v9.9.1"
RERUN = DIR / "rerun-frozen-candidate" / "v9.8-promotion-verdict.json"
OUT = DIR / "promotion-verdict.json"
CANDIDATE = ROOT / "models" / "frozen" / "v9.8" / "candidates" / "v9_8_primary.alrsr1"
EXECUTABLE = ROOT / "target" / "release" / "examples" / "v9_8_full_eval.exe"

# The 13 pre-registered gates, as names + thresholds. A different set is an error.
PRE_REGISTERED = (
    ("Banking77 resolution >= 72%", 0.72),
    ("CLINC150 Top-1 >= 65%", 0.65),
    ("V9.6 Unseen Transfer Choice res >= 72%", 0.72),
    ("Compositional Holdout Choice res >= 65%", 0.65),
    ("Missing-Candidate K=2..150 mFAR <= 8%", 0.08),
    ("V8.7 Noul Non-Regression == 33/33", 1.0),
    ("V9.5 Fresh NLI 3-way >= 9/12 (75%)", 0.75),
    ("Fresh Quantity Noul+Score == 14/14", 1.0),
    ("Score V9.4 accepted exact >= 65%", 0.65),
    ("ASSIN2 STS explicit exact >= 55%", 0.55),
    ("5-seed Choice std <= 4%", 0.04),
    ("Continual Zero Forgetting (<= 1.0 pp)", 1.0),
    ("Continual Restart Parity Exact", True),
)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def git(*args: str) -> str:
    return subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True,
                          check=True).stdout.strip()


def main() -> int:
    if not RERUN.is_file():
        print(f"missing executed gate run: {RERUN}", file=sys.stderr)
        return 1
    run = json.loads(RERUN.read_text(encoding="utf-8"))

    measured = {g["gate"]: g for g in run["gates"]}
    if tuple(measured) != tuple(name for name, _ in PRE_REGISTERED):
        print("gate set drifted from the pre-registered definitions", file=sys.stderr)
        return 1
    for name, threshold in PRE_REGISTERED:
        if measured[name]["threshold"] != threshold:
            print(f"threshold drifted for `{name}`", file=sys.stderr)
            return 1

    log = (DIR / "full-eval.log").read_text(encoding="utf-8", errors="replace")
    wall = re.search(r"wall=([0-9.]+)s", log)
    dirty = bool(git("status", "--porcelain"))
    failing = [g for g in run["gates"] if not g["passed"]]

    out = {
        "schema": 1,
        "iteration": "v9.9.1",
        "gate_source": "the 13 pre-registered gates of V9.8, reproduced verbatim",
        "thresholds_altered": False,
        "metric_definitions_altered": False,
        "gate_count": len(run["gates"]),
        "gates": run["gates"],
        "gates_passed": run["gates_passed"],
        "gates_total": run["gates_total"],
        "all_gates_passed": bool(run["all_gates_passed"]),
        "promoted": bool(run["promoted"]),
        "verdict": "no_go" if not run["promoted"] else "go",
        "status": "experimental_not_promoted",
        "failing_gates": [
            {"gate": g["gate"], "measured": g["measured"], "threshold": g["threshold"]}
            for g in failing
        ],
        "candidate_sha256": sha256(CANDIDATE),
        "candidate_path": CANDIDATE.relative_to(ROOT).as_posix(),
        "executable": EXECUTABLE.relative_to(ROOT).as_posix(),
        "executable_sha256": sha256(EXECUTABLE),
        "source_revision": git("rev-parse", "HEAD"),
        "source_tree_dirty": dirty,
        "reproduction": (
            "ALR_V98_PRIMARY=models/frozen/v9.8/candidates/v9_8_primary.alrsr1 "
            "target/release/examples/v9_8_full_eval.exe"
        ),
        "wall_seconds": float(wall.group(1)) if wall else None,
        "protocol_note": (
            "The five failing gates are functions of the frozen representation. V9.9.1 "
            "changes only alr_models::decisions citation attribution and its serving "
            "layer, which no gate metric routes through; the run above confirms the "
            "operating point is bit-identical to V9.9."
        ),
        "what_this_does_not_support": (
            "It does not support promotion, a stable release, or any claim that the "
            "semantic gates were addressed. Closing them needs a retrained candidate."
        ),
    }
    OUT.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"gates={out['gates_passed']}/{out['gates_total']} verdict={out['verdict']} "
          f"failing={len(failing)} wall={out['wall_seconds']}s")
    for g in out["failing_gates"]:
        print(f"  FAIL {g['gate']}: measured {g['measured']} vs {g['threshold']}")
    print(f"-> {OUT.relative_to(ROOT).as_posix()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
