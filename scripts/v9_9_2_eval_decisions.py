#!/usr/bin/env python3
"""ALR V9.9.2 Decisions evaluation: regression (v9_9) + heldout (v9_9_1).

Runs each scenario through the locally built `alr decisions` binary (CPU-only,
offline) and records:
  * answers + action_authorized (must be false)
  * compatibility mode
  * per-scenario wall time
Writes data/audit/v9/v9.9.2/decisions-regression.json and decisions-heldout.json.

Usage:
  .venv-gpu\Scripts\python.exe scripts/v9_9_2_eval_decisions.py
"""
from __future__ import annotations

import json
import subprocess
import tempfile
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parent
ALR_BIN = ROOT / "target" / "release" / "alr.exe"
AUDIT_DIR = ROOT / "data" / "audit" / "v9" / "v9.9.2"
REGRESSION_CORPUS = ROOT / "data" / "eval" / "decisions" / "v9_9"
HOLDOUT_CORPUS = ROOT / "data" / "eval" / "decisions" / "v9_9_1"


def run_decision(payload: dict) -> dict:
    t0 = time.perf_counter()
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8") as tf:
        json.dump(payload, tf, ensure_ascii=False)
        tmp_path = tf.name
    try:
        result = subprocess.run(
            [str(ALR_BIN), "decisions", "--input", tmp_path],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
        )
    finally:
        try:
            Path(tmp_path).unlink()
        except OSError:
            pass
    dt = time.perf_counter() - t0
    out = {
        "ok": result.returncode == 0,
        "elapsed_ms": round(dt * 1000.0, 2),
        "stdout_tail": result.stdout[-500:] if result.returncode != 0 else "",
        "stderr_tail": result.stderr[-500:] if result.returncode != 0 else "",
    }
    if result.returncode == 0:
        try:
            parsed = json.loads(result.stdout)
            answers = parsed.get("answers", {})
            out["answers"] = answers
            out["question_count"] = len(answers)
            out["compatibility_mode"] = parsed.get("compatibility_mode")
            out["all_action_authorized_false"] = all(
                a.get("action_authorized") is False for a in answers.values()
            )
        except json.JSONDecodeError:
            out["parse_error"] = True
            out["stdout_tail"] = result.stdout[-500:]
    return out


def eval_corpus(corpus_dir: Path) -> list[dict]:
    results = []
    requests_dir = corpus_dir / "requests"
    gold_dir = corpus_dir / "gold"
    for req_path in sorted(requests_dir.glob("*.json")):
        payload = json.loads(req_path.read_text(encoding="utf-8"))
        name = req_path.name
        res = run_decision(payload)
        res["scenario"] = name
        res["request"] = str(req_path.relative_to(ROOT))
        # Gold comparison (structural only: count + polarity keys present).
        gold_path = gold_dir / name
        if gold_path.is_file():
            gold = json.loads(gold_path.read_text(encoding="utf-8"))
            res["gold_question_count"] = len(gold.get("questions", gold)) if isinstance(gold, dict) else None
        results.append(res)
        print(f"  [{name}] questions={res.get('question_count')} ok={res['ok']} "
              f"auth_false={res.get('all_action_authorized_false')} ms={res['elapsed_ms']}")
    return results


def main() -> int:
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)
    if not ALR_BIN.is_file():
        print(f"alr binary not found: {ALR_BIN}", file=__import__("sys").stderr)
        return 1

    regression = eval_corpus(REGRESSION_CORPUS)
    heldout = eval_corpus(HOLDOUT_CORPUS)

    regression_report = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "decisions_regression",
        "corpus": str(REGRESSION_CORPUS.relative_to(ROOT)),
        "scenarios": len(regression),
        "all_ok": all(r["ok"] for r in regression),
        "all_action_authorized_false": all(r.get("all_action_authorized_false") for r in regression),
        "results": regression,
    }
    heldout_report = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "decisions_heldout",
        "corpus": str(HOLDOUT_CORPUS.relative_to(ROOT)),
        "scenarios": len(heldout),
        "all_ok": all(r["ok"] for r in heldout),
        "all_action_authorized_false": all(r.get("all_action_authorized_false") for r in heldout),
        "results": heldout,
    }

    (AUDIT_DIR / "decisions-regression.json").write_text(
        json.dumps(regression_report, indent=2), encoding="utf-8"
    )
    (AUDIT_DIR / "decisions-heldout.json").write_text(
        json.dumps(heldout_report, indent=2), encoding="utf-8"
    )
    print(json.dumps({
        "regression": regression_report["all_ok"],
        "regression_auth_false": regression_report["all_action_authorized_false"],
        "heldout": heldout_report["all_ok"],
        "heldout_auth_false": heldout_report["all_action_authorized_false"],
    }, indent=2))
    return 0 if regression_report["all_ok"] and heldout_report["all_ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
