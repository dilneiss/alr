"""Reconstruct the registered V9.6 historical quantity regression from raw outcomes."""
from __future__ import annotations

import json
from pathlib import Path

DATASET = "data/eval/v9/v9_3_reasoning_suite.jsonl"
STATES = {"TRUE", "FALSE", "UNKNOWN", "CONFLICTING_EVIDENCE"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def derive_rows(root: Path, raw: dict) -> list[dict]:
    """Match the historical evaluator's exact filter and current producer order."""
    registered = [json.loads(line) for line in (root / DATASET).read_text(encoding="utf-8").splitlines() if line.strip()]
    suite = [r for r in registered if r["split"] == "eval" and r["task"] == "noul_4state"]
    observed = raw["noul"]["cases"]["eval_78_4state"]
    require(len(suite) == len(observed) == 78, "R09: incomplete parent inventory")
    require(len({r["id"] for r in suite}) == 78, "R09: duplicate registered case")
    rows = []
    for index, (gold, actual) in enumerate(zip(suite, observed)):
        require(actual["id"] == f"eval_78_4state:{index}" and actual["gold"] == gold["expected_state"]
                and actual["gold"] in STATES and actual["prediction"] in STATES,
                "R09: parent case identity, gold or prediction mismatch")
        if "quantity" in gold["phenomena"]:
            rows.append({"id": gold["id"], "producer_id": actual["id"],
                         "gold": gold["expected_state"], "prediction": actual["prediction"]})
    require(len(rows) == 10, "R09: incomplete registered quantity inventory")
    return rows


def validate_capture(root, raw, log, candidate, binary, snapshot):
    from v9_9_3_build_evidence import SEED_INPUTS, sha, validate_seed_capture, validate_capture_log

    inputs = {path: sha(root / path) for path in sorted(SEED_INPUTS)}
    validate_seed_capture(raw, sha(candidate), sha(binary), snapshot, inputs)
    validate_capture_log(raw, log, binary, candidate)
    return derive_rows(root, raw)
