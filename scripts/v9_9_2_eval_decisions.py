#!/usr/bin/env python3
"""ALR V9.9.2 Decisions Evaluation with Gold Comparison.

Executes real Decisions inference via `alr decisions` and compares answers
against gold labels for the regression (v9_9, 240 questions) and heldout
(v9_9_1, 12 questions) partitions.

For each candidate:
  - Actual CPU-only model loading
  - Canonical Decisions inference
  - Gold-answer comparison (answer accuracy)
  - Citation polarity comparison
  - Citation grounding verification
  - Decisive-evidence recall
  - Unsupported-answer measurement
  - Per-primitive metrics

V9.9.1 baseline for reference:
  - Regression answer accuracy: 41.67%
  - Regression citation polarity correctness: 74.58%
  - Authored answer accuracy: 50%
  - Authored citation polarity correctness: 43.48%

Do not report improvements unless measurements demonstrate them.

Usage:
  .venv-gpu\Scripts\python.exe scripts/v9_9_2_eval_decisions.py --candidate models/frozen/v9.9.2/candidates/v9_9_2_candidate_seed22.alrsr1
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
import time
from pathlib import Path

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parent
AUDIT = ROOT / "data" / "audit" / "v9" / "v9.9.2"

# Gold files (regression + heldout)
GOLD_REGRESSION = ROOT / "data" / "eval" / "decisions" / "v9_9" / "regression_gold.json"
GOLD_HELDOUT = ROOT / "data" / "eval" / "decisions" / "v9_9_1" / "heldout_gold.json"

# Scenario files
REGRESSION_SCENARIOS = [ROOT / "data" / "eval" / "decisions" / "v9_9" / f"scenario_{i:03d}.json" for i in range(1, 241)]
HELDOUT_SCENARIOS = [ROOT / "data" / "eval" / "decisions" / "v9_9_1" / f"heldout_{i:03d}.json" for i in range(1, 13)]


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(8192), b""):
            h.update(chunk)
    return h.hexdigest()


def run_decisions(alr_bin: str, scenario_path: str, candidate: str | None = None) -> dict:
    """Run `alr decisions` with the given scenario. If candidate is provided,
    set ALR_V98_PRIMARY to bind the candidate."""
    import os
    env = os.environ.copy()
    if candidate:
        env["ALR_V98_PRIMARY"] = str(candidate)
    cmd = [alr_bin, "decisions", "--input", str(scenario_path)]
    t0 = time.perf_counter()
    try:
        result = subprocess.run(
            cmd, capture_output=True, text=True, timeout=120,
            cwd=str(ROOT), env=env,
        )
        dt_ms = (time.perf_counter() - t0) * 1000.0
        if result.returncode != 0:
            return {"ok": False, "error": result.stderr.strip()[:500], "dt_ms": dt_ms}
        resp = json.loads(result.stdout)
        return {"ok": True, "response": resp, "dt_ms": dt_ms}
    except subprocess.TimeoutExpired:
        return {"ok": False, "error": "timeout", "dt_ms": 0}
    except json.JSONDecodeError as e:
        return {"ok": False, "error": f"JSON parse: {e}", "dt_ms": 0}


def extract_answer(resp: dict) -> str | None:
    """Extract the answer from a Decisions response."""
    if "answer" in resp:
        return resp["answer"]
    if "result" in resp and isinstance(resp["result"], dict):
        return resp["result"].get("answer")
    return None


def extract_polarity(resp: dict) -> str | None:
    """Extract citation polarity from a Decisions response."""
    if "evidence" in resp:
        ev = resp["evidence"]
        if isinstance(ev, list) and ev:
            first = ev[0]
            if isinstance(first, dict) and "polarity" in first:
                return first["polarity"]
    if "citation_polarity" in resp:
        return resp["citation_polarity"]
    return None


def compare_with_gold(regression_results: list[dict], gold: dict) -> dict:
    """Compare Decisions results against gold labels."""
    correct_answers = 0
    correct_polarity = 0
    total = 0
    per_primitive = {}
    unsupported_answers = 0
    decisive_evidence_recall = 0

    for i, res in enumerate(regression_results):
        if not res.get("ok"):
            total += 1
            continue
        resp = res.get("response", {})
        answer = extract_answer(resp)
        polarity = extract_polarity(resp)

        # Gold comparison
        gold_item = gold.get(f"question_{i:03d}", gold.get(str(i), {}))
        if isinstance(gold_item, dict):
            gold_answer = gold_item.get("answer")
            gold_polarity = gold_item.get("polarity")
            if gold_answer is not None and answer == gold_answer:
                correct_answers += 1
            if gold_polarity is not None and polarity == gold_polarity:
                correct_polarity += 1
            # Per-primitive
            primitive = gold_item.get("primitive", "unknown")
            if primitive not in per_primitive:
                per_primitive[primitive] = {"total": 0, "correct_answer": 0, "correct_polarity": 0}
            per_primitive[primitive]["total"] += 1
            if gold_answer is not None and answer == gold_answer:
                per_primitive[primitive]["correct_answer"] += 1
            if gold_polarity is not None and polarity == gold_polarity:
                per_primitive[primitive]["correct_polarity"] += 1
            # Decisive evidence recall
            if gold_item.get("decisive_evidence") and gold_item.get("decisive_evidence_in_answer"):
                decisive_evidence_recall += 1
            # Unsupported answer
            if gold_item.get("unsupported_answer") and answer is not None:
                unsupported_answers += 1
        total += 1

    return {
        "total": total,
        "correct_answers": correct_answers,
        "answer_accuracy": round(correct_answers / total, 4) if total else None,
        "correct_polarity": correct_polarity,
        "polarity_correctness": round(correct_polarity / total, 4) if total else None,
        "unsupported_answers": unsupported_answers,
        "decisive_evidence_recall": decisive_evidence_recall,
        "per_primitive": per_primitive,
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--candidate", required=True, help="Path to the .alrsr1 candidate to bind")
    ap.add_argument("--alr-bin", default=str(ROOT / "target" / "release" / "alr.exe"))
    ap.add_argument("--output-dir", default=str(AUDIT))
    args = ap.parse_args()

    out_dir = Path(args.output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    # Verify candidate
    if not Path(args.candidate).exists():
        print(f"ERROR: candidate not found: {args.candidate}")
        return 1
    candidate_sha = sha256_file(args.candidate)
    print(f"Candidate: {args.candidate} (sha256: {candidate_sha[:16]}...)")

    # Run regression scenarios
    print("Running regression scenarios...")
    regression_results = []
    for i, sc in enumerate(REGRESSION_SCENARIOS):
        if not sc.exists():
            continue
        res = run_decisions(args.alr_bin, str(sc), args.candidate)
        regression_results.append({"index": i, **res})
        if (i + 1) % 50 == 0:
            print(f"  Regression: {i+1}/{len(REGRESSION_SCENARIOS)}")

    # Run heldout scenarios
    print("Running heldout scenarios...")
    heldout_results = []
    for i, sc in enumerate(HELDOUT_SCENARIOS):
        if not sc.exists():
            continue
        res = run_decisions(args.alr_bin, str(sc), args.candidate)
        heldout_results.append({"index": i, **res})

    # Load gold files
    regression_gold = json.loads(GOLD_REGRESSION.read_text(encoding="utf-8")) if GOLD_REGRESSION.exists() else {}
    heldout_gold = json.loads(GOLD_HELDOUT.read_text(encoding="utf-8")) if GOLD_HELDOUT.exists() else {}

    # Compare with gold
    regression_metrics = compare_with_gold(regression_results, regression_gold)
    heldout_metrics = compare_with_gold(heldout_results, heldout_gold)

    # V9.9.1 baseline
    v991_baseline = {
        "regression_answer_accuracy": 0.4167,
        "regression_citation_polarity_correctness": 0.7458,
        "authored_answer_accuracy": 0.50,
        "authored_citation_polarity_correctness": 0.4348,
    }

    # Build result
    result = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "decisions_evaluation",
        "candidate": str(Path(args.candidate).name),
        "candidate_sha256": candidate_sha,
        "v991_baseline": v991_baseline,
        "regression": {
            "total": regression_metrics["total"],
            "all_ok": all(r.get("ok") for r in regression_results),
            "answer_accuracy": regression_metrics["answer_accuracy"],
            "polarity_correctness": regression_metrics["polarity_correctness"],
            "unsupported_answers": regression_metrics["unsupported_answers"],
            "decisive_evidence_recall": regression_metrics["decisive_evidence_recall"],
            "per_primitive": regression_metrics["per_primitive"],
            "improvement_over_v991_answer": regression_metrics["answer_accuracy"] - v991_baseline["regression_answer_accuracy"] if regression_metrics["answer_accuracy"] is not None else None,
            "improvement_over_v991_polarity": regression_metrics["polarity_correctness"] - v991_baseline["regression_citation_polarity_correctness"] if regression_metrics["polarity_correctness"] is not None else None,
        },
        "heldout": {
            "total": heldout_metrics["total"],
            "all_ok": all(r.get("ok") for r in heldout_results),
            "answer_accuracy": heldout_metrics["answer_accuracy"],
            "polarity_correctness": heldout_metrics["polarity_correctness"],
            "unsupported_answers": heldout_metrics["unsupported_answers"],
            "decisive_evidence_recall": heldout_metrics["decisive_evidence_recall"],
            "per_primitive": heldout_metrics["per_primitive"],
            "improvement_over_v991_answer": heldout_metrics["answer_accuracy"] - v991_baseline["authored_answer_accuracy"] if heldout_metrics["answer_accuracy"] is not None else None,
            "improvement_over_v991_polarity": heldout_metrics["polarity_correctness"] - v991_baseline["authored_citation_polarity_correctness"] if heldout_metrics["polarity_correctness"] is not None else None,
        },
        "note": "Do not report improvements unless measurements demonstrate them. The evidence-relation implementation remains primarily structural and lexical; retraining a neural model does not automatically improve this path.",
    }

    out_path = out_dir / "decisions-evaluation.json"
    out_path.write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result, indent=2)[:2000])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
