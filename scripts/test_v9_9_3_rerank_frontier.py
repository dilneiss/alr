"""Regression checks for candidate-conditioned ranking research diagnostics.

These deliberately small, synthetic cases exercise padding and missing-gold
semantics. No protected evaluation split or trained weights are consulted.
"""

from __future__ import annotations

import unittest

from v9_9_3_rerank_frontier import evaluate, evaluate_cross_only, prep


def candidate(label: str, cc: float = 0.0, cross: float = 0.0) -> dict:
    return {
        "label": label,
        "cc": cc,
        "cos384": 0.0,
        "mq": 0.0,
        "mc": 0.0,
        "cross": cross,
        "pair": 0.0,
        "ent": 0.0,
        "con": 0.0,
        "cmdneg": 0.0,
    }


def row(gold: str, *candidates: dict) -> dict:
    return {"split": "cal_synthetic", "group": "present", "gold": gold, "candidates": list(candidates)}


class RerankFrontierAccuracyTests(unittest.TestCase):
    def test_padding_is_excluded_from_cross_logit_centering(self) -> None:
        samples = [
            row("a", candidate("a", cc=5), candidate("b"), candidate("c")),
            row("a", candidate("a", cc=0.74, cross=0), candidate("b", cross=4)),
        ]
        data = prep(samples)
        self.assertIsNotNone(data)
        score = evaluate(data, (1.0, 0.0, 1.0, 0.0), 0)
        # With correct per-row centering, the second row favors "b".
        # Treating the third (padded) score as zero would favor "a".
        self.assertEqual(score["top1"], 0.5)
        self.assertEqual(score["gold_in_pool"], 1.0)
        self.assertEqual(score["gold_in_shortlist"], 1.0)
        self.assertEqual(evaluate(data, (1.0, 0.0, 1.0, 0.0), 1)["top1"], 1.0)

    def test_cross_only_does_not_select_invalid_zero_padding(self) -> None:
        data = prep([
            row("a", candidate("a", cross=-1), candidate("b", cross=-2), candidate("c", cross=-3)),
            row("a", candidate("a", cross=-10)),
        ])
        self.assertIsNotNone(data)
        self.assertEqual(evaluate_cross_only(data)["top1"], 1.0)

    def test_missing_gold_never_earns_a_correct_ranking(self) -> None:
        data = prep([row("missing", candidate("a", cc=1), candidate("b"))])
        self.assertIsNotNone(data)
        score = evaluate(data, (1.0, 0.0, 0.0, 0.0), 0)
        self.assertEqual(score["top1"], 0.0)
        self.assertEqual(score["gold_in_shortlist"], 0.0)
        self.assertEqual(score["gold_in_pool"], 0.0)
        self.assertEqual(score["missing_gold_count"], 1)
        self.assertEqual(evaluate_cross_only(data)["top1"], 0.0)

    def test_duplicate_gold_labels_are_accepted_by_identity(self) -> None:
        data = prep([row("a", candidate("a", cc=1), candidate("a", cc=2))])
        self.assertIsNotNone(data)
        self.assertEqual(evaluate(data, (1.0, 0.0, 0.0, 0.0), 0)["top1"], 1.0)

    def test_present_row_without_candidates_fails_closed(self) -> None:
        with self.assertRaisesRegex(ValueError, "without any candidates"):
            prep([row("a")])


if __name__ == "__main__":
    unittest.main()
