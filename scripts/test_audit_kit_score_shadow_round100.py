#!/usr/bin/env python3
"""Synthetic integrity tests for label-blind, development-only Score shadow audits."""

import copy
import unittest

from audit_kit_score_shadow_round100 import compare_shadow, independent_outcome, selective_calibration


def fixtures():
    baseline = {
        "partition": "dev", "dataset_sha256": "catalog-digest",
        "raw": {
            "by_primitive": [{"primitive": "score", "exact_matches": 1, "exact_accuracy": 0.5}],
            "records": [
                {"app": "app", "question": "q", "primitive": "score", "predicted": 1,
                 "expected": 1, "confidence": 0.6, "correct": True, "abstained": False,
                 "probabilities": {"0": 0.25, "1": 0.25, "2": 0.25, "3": 0.25}},
                {"app": "app", "question": "q", "primitive": "score", "predicted": 1.5,
                 "expected": 3, "confidence": 0.5, "correct": False, "abstained": False,
                 "probabilities": {"0": 0.25, "1": 0.25, "2": 0.25, "3": 0.25}},
            ]}}
    shadow = {
        "partition": "dev", "purpose": "development_only_shadow_not_promoted",
        "catalog_sha256": "catalog-digest", "score_checks": 2,
        "rows": [
            {"app": "app", "question": "q", "occurrence": 0, "levels": 4,
             "predicted": None, "abstained": True, "confidence": 0.0,
             "probabilities": [0.25] * 4, "reason": "unsupported", "support_count": 0,
             "target_source": "unsupported_envelope"},
            {"app": "app", "question": "q", "occurrence": 1, "levels": 4,
             "predicted": 3, "abstained": False, "confidence": 0.9,
             "probabilities": [0.02, 0.03, 0.05, 0.9], "reason": "supported",
             "support_count": 2, "target_source": "plain_text"},
        ]}
    return baseline, shadow


class ShadowAuditTests(unittest.TestCase):
    def test_abstention_is_not_a_midpoint_prediction(self):
        baseline, shadow = fixtures()
        result = compare_shadow(baseline, shadow)["shadow"]
        self.assertEqual(result["coverage"], 0.5)
        self.assertEqual(result["exact_all"], 1)
        self.assertEqual(result["correct_baseline_items_abstained"], 1)
        self.assertEqual(result["base_uniform_4_level_subset"]["total"], 2)

    def test_rejects_protected_partitions_and_catalog_mismatch(self):
        baseline, shadow = fixtures()
        for partition in ("sealed_final", "validation", "calibration"):
            changed = copy.deepcopy(shadow)
            changed["partition"] = partition
            with self.subTest(partition=partition), self.assertRaisesRegex(ValueError, "development"):
                compare_shadow(baseline, changed)
        shadow["catalog_sha256"] = "wrong"
        with self.assertRaisesRegex(ValueError, "catalog identities"):
            compare_shadow(baseline, shadow)

    def test_rejects_label_leakage_duplicates_and_missing_items(self):
        baseline, shadow = fixtures()
        altered = copy.deepcopy(shadow)
        altered["rows"][0]["expected"] = 1
        with self.assertRaisesRegex(ValueError, "label leakage"):
            compare_shadow(baseline, altered)
        altered = copy.deepcopy(shadow)
        altered["rows"][1]["occurrence"] = 0
        with self.assertRaisesRegex(ValueError, "duplicate"):
            compare_shadow(baseline, altered)
        altered["rows"].pop()
        altered["score_checks"] = 1
        with self.assertRaisesRegex(ValueError, "inventory"):
            compare_shadow(baseline, altered)

    def test_calibration_is_selective_and_exactness_is_strict(self):
        self.assertEqual(independent_outcome(None, 2, True), (False, False, None))
        self.assertEqual(independent_outcome(1.5, 2, False), (False, True, 0.5))
        self.assertEqual(independent_outcome(2, [1, 2], False), (True, True, 0))
        self.assertEqual(selective_calibration([])["n"], 0)
        result = selective_calibration([(0.9, False), (0.8, True)])
        self.assertEqual(result["high_confidence_exact_errors"], 1)
        self.assertAlmostEqual(result["brier"], (0.9 ** 2 + 0.2 ** 2) / 2)


if __name__ == "__main__":
    unittest.main()
