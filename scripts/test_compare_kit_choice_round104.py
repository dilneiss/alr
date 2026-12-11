#!/usr/bin/env python3
"""Synthetic fail-closed tests for the independent R104 Choice comparator."""

from copy import deepcopy
import unittest

from compare_kit_choice_round104 import audit, choice_metrics, enforce_zero_regressions, validate


def fixtures():
    rows = [
        {
            "app": "synthetic", "question": "category", "primitive": "choice",
            "category": "test", "predicted": "invoice", "expected": "invoice",
            "confidence": 0.90, "probabilities": {"invoice": 0.9, "contract": 0.1},
            "correct": True, "abstained": False,
        },
        {
            "app": "synthetic", "question": "category", "primitive": "choice",
            "category": "test", "predicted": "invoice", "expected": ["contract"],
            "confidence": 0.85, "probabilities": {"invoice": 0.85, "contract": 0.15},
            "correct": False, "abstained": False,
        },
        {
            "app": "synthetic", "question": "score", "primitive": "score",
            "category": "test", "predicted": 1.0, "expected": 1,
            "confidence": 0.5, "probabilities": {"0": 0.5, "1": 0.5},
            "correct": True, "abstained": False,
        },
        {
            "app": "synthetic", "question": "noul", "primitive": "noul",
            "category": "test", "predicted": 0.90, "expected": True,
            "confidence": 0.90, "probabilities": {},
            "correct": True, "abstained": False,
        },
    ]
    before = {
        "partition": "dev", "invariants": "ok", "dataset_sha256": "sha",
        "engine_version": "test", "raw": {
            "records": rows, "by_primitive": [
                {"primitive": "score", "exact_matches": 1}]
        },
    }
    after = deepcopy(before)
    after["raw"]["records"][1].update({
        "predicted": "contract", "confidence": 0.90, "correct": True,
        "probabilities": {"invoice": 0.1, "contract": 0.9},
    })
    catalog = {"apps": [{"id": "synthetic", "modelo": True, "casos": [
        {"request": {"state": {"contexto": {"rule": "contract"},
                                "texto": "invoice"},
                     "questions": {"category": {"type": "choice", "criteria": {
                         "invoice": "a bill", "contract": "a legal contract"}}}},
         "esperado": {"category": "invoice"}},
        {"request": {"state": {"contexto": {"rule": "invoice"},
                                "texto": "contract"},
                     "questions": {"category": {"type": "choice", "criteria": {
                         "invoice": "a bill", "contract": "a legal contract"}}}},
         "esperado": {"category": ["contract"]}},
    ]}]}
    return before, after, catalog


class ChoiceComparatorTests(unittest.TestCase):
    def test_paired_metrics_and_duplicate_question_occurrence(self):
        before, after, catalog = fixtures()
        result = audit(before, after, catalog)
        self.assertEqual(result["baseline"]["correct"], 1)
        self.assertEqual(result["candidate"]["correct"], 2)
        self.assertEqual(result["wrong_to_correct"], 1)
        self.assertEqual(result["correct_to_wrong"], 0)
        self.assertEqual(result["changes"][0]["key"], ["synthetic", "category", 1])
        self.assertEqual(result["score_baseline"]["exact"], 1)
        self.assertEqual(result["groups"][0]["surface"], "submitted_text")
        enforce_zero_regressions(result)

    def test_regression_gate_rejects_net_gain_with_single_lost_correct_decision(self):
        before, after, catalog = fixtures()
        after["raw"]["records"].append({
            "app": "synthetic", "question": "second", "primitive": "choice",
            "category": "test", "predicted": "invoice", "expected": "invoice",
            "confidence": 0.90, "probabilities": {"invoice": 0.90, "contract": 0.10},
            "correct": True, "abstained": False,
        })
        before["raw"]["records"].append(deepcopy(after["raw"]["records"][-1]))
        # Keep one recovered mistake but turn an independently correct answer
        # into a wrong one; the aggregate gain is zero, not an acceptable trade.
        after["raw"]["records"][-1].update({
            "predicted": "contract", "correct": False, "confidence": 0.85,
            "probabilities": {"invoice": 0.15, "contract": 0.85},
        })
        report = audit(before, after)
        self.assertEqual(report["wrong_to_correct"], 1)
        self.assertEqual(report["correct_to_wrong"], 1)
        self.assertEqual(report["candidate"]["correct"], report["baseline"]["correct"])
        with self.assertRaisesRegex(ValueError, "previously correct decisions became wrong"):
            enforce_zero_regressions(report)

    def test_binary_correctness_brier_and_false_acceptance(self):
        before, _, _ = fixtures()
        metric = choice_metrics(before["raw"]["records"][:2])
        self.assertAlmostEqual(metric["raw_binary_correctness_brier"],
                               ((0.9 - 1) ** 2 + (0.85 - 0) ** 2) / 2)
        self.assertAlmostEqual(metric["selective"]["0.8"]["false_acceptance_rate"], 0.5)
        self.assertEqual(metric["high_confidence_errors_080"], 1)

    def test_protected_partitions_and_modified_gold_are_rejected(self):
        before, after, catalog = fixtures()
        for partition in ("validation", "sealed_final", "calibration"):
            candidate = deepcopy(after)
            candidate["partition"] = partition
            with self.subTest(partition=partition), self.assertRaisesRegex(ValueError, "dev-only"):
                audit(before, candidate, catalog)
        after["raw"]["records"][0]["expected"] = "contract"
        with self.assertRaisesRegex(ValueError, "gold label"):
            audit(before, after, catalog)

    def test_missing_option_and_unrelated_primitive_change_fail_closed(self):
        before, after, catalog = fixtures()
        candidate = deepcopy(after)
        candidate["raw"]["records"][1]["probabilities"] = {"invoice": 1.0}
        with self.assertRaisesRegex(ValueError, "candidate options drifted"):
            audit(before, candidate, catalog)
        candidate = deepcopy(after)
        candidate["raw"]["records"][2]["confidence"] = 0.97
        with self.assertRaisesRegex(ValueError, "Score or Noul changed"):
            audit(before, candidate, catalog)

    def test_invalid_confidence_probability_or_correctness_fails_closed(self):
        before, _, _ = fixtures()
        row = before["raw"]["records"][0]
        for invalid in (float("nan"), float("inf"), -0.2, 1.5):
            mutated = deepcopy(row)
            mutated["confidence"] = invalid
            with self.subTest(confidence=invalid), self.assertRaisesRegex(ValueError, "confidence invalid"):
                validate(mutated)
        mutated = deepcopy(row)
        mutated["correct"] = False
        with self.assertRaisesRegex(ValueError, "correctness inconsistent"):
            validate(mutated)


if __name__ == "__main__":
    unittest.main()
