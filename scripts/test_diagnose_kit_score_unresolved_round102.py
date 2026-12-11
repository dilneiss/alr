#!/usr/bin/env python3
"""Fail-closed tests for the development-only ordinal residual diagnostic."""

from copy import deepcopy
import unittest

from diagnose_kit_score_unresolved_round102 import audit, rubric_key


def fixtures():
    def row(prediction, expected, primitive="score"):
        return {
            "app": "synthetic", "question": "quality", "primitive": primitive,
            "predicted": prediction, "expected": expected,
            "confidence": 0.5, "abstained": False,
            "correct": abs(round(prediction) - expected) <= 1,
            "probabilities": {str(i): 0.25 for i in range(4)},
        }

    baseline = {"partition": "dev", "dataset_sha256": "digest", "raw": {
        "records": [row(1.5, 0), row(1.5, 3)],
        "by_primitive": [{"primitive": "score"}],
    }}
    candidate = deepcopy(baseline)
    candidate["raw"]["records"][0]["predicted"] = 0.0
    candidate["raw"]["records"][0]["correct"] = True
    catalog = {"apps": [{"id": "synthetic", "modelo": True, "casos": [
        {"request": {"questions": {"quality": {"type": "score", "criteria": ["bad", "fair", "good", "great"]}}},
         "esperado": {"quality": 0}},
        {"request": {"questions": {"quality": {"type": "score", "criteria": ["bad", "fair", "good", "great"]}}},
         "esperado": {"quality": 3}},
    ]}]}
    return baseline, candidate, catalog


class ResidualScoreTests(unittest.TestCase):
    def test_groups_by_rubric_and_preserves_occurrences(self):
        b, c, catalog = fixtures()
        result = audit(b, c, catalog)
        self.assertEqual(result["score_checks"], 2)
        self.assertEqual(len(result["groups"]), 1)
        self.assertEqual(result["groups"][0]["candidate_exact"], 1)
        self.assertEqual(result["groups"][0]["unresolved"][0]["occurrence"], 1)

    def test_rejects_protected_partitions_and_label_changes(self):
        b, c, catalog = fixtures()
        for partition in ["validation", "calibration", "sealed_final"]:
            changed = deepcopy(c)
            changed["partition"] = partition
            with self.subTest(partition=partition), self.assertRaisesRegex(ValueError, "only dev"):
                audit(b, changed, catalog)
        c["raw"]["records"][0]["expected"] = 1
        with self.assertRaisesRegex(ValueError, "gold labels"):
            audit(b, c, catalog)

    def test_rejects_incomplete_rubric_inventory(self):
        b, c, catalog = fixtures()
        catalog["apps"][0]["casos"].pop()
        with self.assertRaisesRegex(ValueError, "rubric inventory"):
            audit(b, c, catalog)

    def test_digest_does_not_depend_on_mapping_insertion_order(self):
        a = {"levels": ["low", "high"], "direction": "ascending"}
        b = {"direction": "ascending", "levels": ["low", "high"]}
        self.assertEqual(rubric_key(a), rubric_key(b))
        self.assertNotEqual(rubric_key(a), rubric_key(["low", "high"]))


if __name__ == "__main__":
    unittest.main()
