#!/usr/bin/env python3
"""Deterministic exact-Score oracle and calibration regression tests."""

import math
import unittest

from compare_kit_score_round95 import exact, score_metrics


def report(rows):
    return {
        "raw": {
            "records": rows,
            "by_primitive": [{"primitive": "score"}],
        }
    }


def score_record(predicted, expected, confidence, correct):
    return {
        "primitive": "score",
        "predicted": predicted,
        "expected": expected,
        "confidence": confidence,
        "correct": correct,
        "abstained": False,
    }


class ExactScoreCalibrationTests(unittest.TestCase):
    def test_multi_gold_and_fractional_prediction_are_not_conflated(self):
        good = score_record(2.0, [1, 2], 0.9, True)
        tolerant_only = score_record(1.5, 2, 0.5, True)
        wrong = score_record(3.0, [0, 1], 0.8, False)
        self.assertTrue(exact(good))
        self.assertFalse(exact(tolerant_only))
        self.assertFalse(exact(wrong))

        measured = score_metrics(report([good, tolerant_only, wrong]))
        self.assertEqual(measured["total"], 3)
        self.assertEqual(measured["exact"], 1)
        self.assertEqual(measured["historical_tolerant"], 2)
        self.assertEqual(measured["exact_high_confidence_errors"], 1)
        self.assertEqual(measured["high_confidence_count"], 2)
        self.assertAlmostEqual(measured["exact_score_ece_raw"], (0.1 + 0.5 + 0.8) / 3)
        self.assertAlmostEqual(
            measured["exact_score_brier_raw"],
            (0.1 ** 2 + 0.5 ** 2 + 0.8 ** 2) / 3,
        )

    def test_invalid_confidence_fails_closed(self):
        for invalid in [float("nan"), float("inf"), -0.1, 1.01, "0.9", True]:
            with self.subTest(confidence=repr(invalid)):
                with self.assertRaisesRegex(ValueError, "Score confidence"):
                    score_metrics(report([score_record(0.0, 0, invalid, True)]))

    def test_nonfinite_or_absent_score_is_never_exact(self):
        for predicted in [None, float("nan"), float("inf"), True]:
            self.assertFalse(exact(score_record(predicted, [0, 1], 0.5, False)))


if __name__ == "__main__":
    unittest.main()
