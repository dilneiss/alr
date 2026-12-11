"""Synthetic tests for ranking failure attribution; no private datasets."""

from __future__ import annotations

import json
import unittest

from v9_9_3_ranking_failure_slices import read_exposed_rows, summarize


def observation(
    group: str,
    gold: str | None,
    top1: str,
    choice: str,
    accepted: bool,
    candidates: list[tuple[str, float]],
) -> dict:
    return {
        "split": "bank_cal",
        "group": group,
        "gold": gold,
        "top1": top1,
        "choice": choice,
        "accepted": accepted,
        "candidates": [{"label": label, "final": score} for label, score in candidates],
    }


class RankingFailureSliceTests(unittest.TestCase):
    def test_ranking_and_abstention_are_counted_separately(self) -> None:
        rows = [
            observation("present", "a", "a", "a", True, [("a", 0.8), ("b", 0.3)]),
            observation("present", "b", "c", "c", True, [("b", 0.7), ("c", 0.9)]),
            observation("present", "b", "b", "", False, [("b", 0.9), ("c", 0.1)]),
            observation("absent", None, "a", "a", True, [("a", 0.9)]),
            observation("absent", None, "", "", False, []),
        ]
        result = summarize(rows)
        self.assertEqual(result["top1"], 0.666667)
        self.assertEqual(result["correct_resolution"], 0.333333)
        self.assertEqual(result["accepted_present_accuracy"], 0.5)
        self.assertEqual(result["absent_false_accept_rate"], 0.5)
        self.assertEqual(result["abstained_present_count"], 1)
        self.assertEqual(result["gold_in_top_2"], 1.0)
        self.assertEqual(result["confusions"], [{"gold": "b", "predicted": "c", "count": 1}])

    def test_missing_gold_and_missing_labels_are_not_silenced(self) -> None:
        rows = [observation("present", "b", "a", "", False, [("a", 0.9)])]
        self.assertEqual(summarize(rows)["missing_gold_count"], 1)
        with self.assertRaisesRegex(ValueError, "must have gold"):
            summarize([observation("present", None, "", "", False, [])])

    def test_protected_or_unknown_splits_fail_closed(self) -> None:
        valid = observation("present", "a", "a", "a", True, [])
        self.assertEqual(len(read_exposed_rows([json.dumps(valid)])), 1)
        for split in ["protected_final", "sealed_eval", "other"]:
            data = {**valid, "split": split}
            with self.assertRaisesRegex(ValueError, "Unrecognized or protected split"):
                read_exposed_rows([json.dumps(data)])


if __name__ == "__main__":
    unittest.main()
