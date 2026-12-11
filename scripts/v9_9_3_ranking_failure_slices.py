#!/usr/bin/env python3
"""Diagnose intent-ranking failures from already exposed V9.9.3 development pools.

This is a read-only, post-hoc diagnostic. It must never select model weights,
modify an artifact, or count as a protected-final acceptance measurement.
Only aggregate statistics and class labels are emitted; raw utterances are not.
"""

from __future__ import annotations

import argparse
import collections
import hashlib
import json
from pathlib import Path
from typing import Iterable

ROOT = Path(__file__).resolve().parent.parent
ALLOWED_SPLITS = frozenset({
    "bank_cal", "clinc_cal", "eval_bank", "eval_bank_paraphrase",
    "eval_clinc", "eval_clinc_paraphrase", "eval_natural_oos",
})


def share(numerator: int, denominator: int) -> float | None:
    return round(numerator / denominator, 6) if denominator else None


def summarize(rows: list[dict]) -> dict:
    if any(r.get("group") == "present" and not r.get("gold") for r in rows):
        raise ValueError("Present observations must have gold labels")
    present = [r for r in rows if r.get("group") == "present" and r.get("gold")]
    absent = [r for r in rows if r.get("group") != "present"]
    rank_hist = collections.Counter()
    confusion = collections.Counter()
    right_top1 = 0
    correct_resolution = 0
    accepted_present = 0
    accepted_correct = 0
    gold_missing = 0
    for row in present:
        gold = row["gold"]
        top1 = row.get("top1")
        hit = top1 == gold
        right_top1 += hit
        if not hit and top1:
            confusion[(gold, top1)] += 1

        chosen = row.get("choice")
        accepted = bool(row.get("accepted"))
        accepted_present += accepted
        correct_resolution += accepted and chosen == gold
        accepted_correct += accepted and chosen == gold

        # The dump contains each candidate's final runtime score. Sorting
        # explicitly avoids assuming that the JSONL serializer preserved rank.
        candidates = sorted(
            row.get("candidates", []),
            key=lambda c: float(c["final"]),
            reverse=True,
        )
        gold_position = next(
            (i + 1 for i, c in enumerate(candidates) if c["label"] == gold),
            None,
        )
        if gold_position is None:
            gold_missing += 1
        else:
            rank_hist[gold_position] += 1

    false_accept = sum(bool(row.get("accepted")) for row in absent)
    return {
        "n_present": len(present),
        "n_absent": len(absent),
        "top1": share(right_top1, len(present)),
        "correct_resolution": share(correct_resolution, len(present)),
        "accepted_present_accuracy": share(accepted_correct, accepted_present),
        "accepted_present_count": accepted_present,
        "abstained_present_count": len(present) - accepted_present,
        "absent_false_accept_rate": share(false_accept, len(absent)),
        "missing_gold_count": gold_missing,
        "gold_in_top_2": share(sum(v for rank, v in rank_hist.items() if rank <= 2), len(present)),
        "gold_in_top_5": share(sum(v for rank, v in rank_hist.items() if rank <= 5), len(present)),
        "gold_in_top_10": share(sum(v for rank, v in rank_hist.items() if rank <= 10), len(present)),
        "confusions": [
            {"gold": gold, "predicted": predicted, "count": count}
            for (gold, predicted), count in confusion.most_common(10)
        ],
    }


def read_exposed_rows(lines: Iterable[str]) -> dict[str, list[dict]]:
    grouped: dict[str, list[dict]] = collections.defaultdict(list)
    for lineno, line in enumerate(lines, start=1):
        if not line.strip():
            continue
        row = json.loads(line)
        split = row.get("split")
        if split not in ALLOWED_SPLITS:
            raise ValueError(f"Unrecognized or protected split at line {lineno}: {split}")
        grouped[split].append(row)
    return grouped


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--input",
        default="data/audit/v9/v9.9.3/shortlists-seed104.jsonl",
    )
    parser.add_argument("--out", help="Optional JSON diagnostic output (must not already exist)")
    args = parser.parse_args()
    path = (ROOT / args.input).resolve()
    with path.open(encoding="utf-8") as source:
        grouped = read_exposed_rows(source)
    result = {
        "schema": 1,
        "round": "v9.9.3",
        "evidence_class": "exposed_development_diagnostic_only",
        "protected_final_data_used": False,
        "input_sha256": hashlib.sha256(path.read_bytes()).hexdigest(),
        "splits": {name: summarize(rows) for name, rows in sorted(grouped.items())},
    }
    output = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    if args.out:
        destination = ROOT / args.out
        destination.parent.mkdir(parents=True, exist_ok=True)
        with destination.open("x", encoding="utf-8") as file:
            file.write(output)
    print(output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
