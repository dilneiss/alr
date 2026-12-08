"""Synthetic tests for paired Decisions diagnostics."""
import math
import unittest

from v9_9_3_compare_decisions import compare, score_metrics


class ScoreMetricTests(unittest.TestCase):
    def test_numeric_error_is_separate_from_exact_correctness(self):
        rows = {
            "a": {"id": "v99_vendor_000/maturity", "scenario_id": "v99_vendor_000",
                  "primitive": "score", "gold_answer": 2, "answer": 1.999, "correct": False},
            "b": {"id": "v99_vendor_001/maturity", "scenario_id": "v99_vendor_001",
                  "primitive": "score", "gold_answer": 0, "answer": 0.0, "correct": True},
            "c": {"id": "v99_refund_000/urgency", "scenario_id": "v99_refund_000",
                  "primitive": "score", "gold_answer": 2, "answer": 1.5, "correct": False},
        }
        result = score_metrics(rows)
        self.assertEqual(result["overall"]["questions"], 3)
        self.assertEqual(result["overall"]["exact_correct"], 1)
        self.assertAlmostEqual(result["overall"]["mae"], 0.167)
        self.assertEqual(result["overall"]["within_0_001"], 2)
        self.assertEqual(result["by_family"]["vendor"]["questions"], 2)
        self.assertEqual(result["by_family"]["refund"]["questions"], 1)

    def test_no_score_rows(self):
        self.assertIsNone(score_metrics({
            "a": {"id": "v99_vendor_000/x", "scenario_id": "v99_vendor_000",
                  "primitive": "noul", "gold_answer": True, "answer": True, "correct": True}
        }))

    def test_boolean_is_not_a_numeric_score(self):
        rows = {"a": {"id": "v99_vendor_000/maturity", "scenario_id": "v99_vendor_000",
                      "primitive": "score", "gold_answer": True, "answer": 1, "correct": False}}
        with self.assertRaises(ValueError):
            score_metrics(rows)

    def test_non_finite_prediction_is_rejected(self):
        rows = {"a": {"id": "v99_vendor_000/maturity", "scenario_id": "v99_vendor_000",
                      "primitive": "score", "gold_answer": 1, "answer": math.nan, "correct": False}}
        with self.assertRaises(ValueError):
            score_metrics(rows)

    def test_score_abstention_reduces_coverage_without_fake_error(self):
        rows = {
            "a": {"id": "v99_vendor_000/maturity", "scenario_id": "v99_vendor_000",
                  "primitive": "score", "gold_answer": 2, "answer": None, "correct": False},
            "b": {"id": "v99_vendor_001/maturity", "scenario_id": "v99_vendor_001",
                  "primitive": "score", "gold_answer": 0, "answer": 0.0, "correct": True},
        }
        result = score_metrics(rows)["overall"]
        self.assertEqual(result["questions"], 2)
        self.assertEqual(result["resolved"], 1)
        self.assertEqual(result["abstained"], 1)
        self.assertEqual(result["coverage"], 0.5)
        self.assertEqual(result["mae"], 0.0)


class NoulUnknownRetentionTests(unittest.TestCase):
    @staticmethod
    def report(rows):
        answers = []
        decisive = []
        for row in rows:
            answers.append({
                "id": row["id"],
                "primitive": "noul",
                "gold_answer": row["gold"],
                "answer": row["state"],
                "predicted_state": row["state"],
                "correct": row["correct"],
            })
            decisive.append({
                "id": row["id"],
                "decisive_evidence_ids": [],
                "cited_evidence_ids": [],
            })
        return {
            "candidate_binding": "verified",
            "development_only": True,
            "candidate": {"sha256": "a" * 64},
            "partitions": {
                "regression": {
                    "candidate_binding_verified": True,
                    "questions": len(answers),
                    "correct_answers": sum(row["correct"] for row in answers),
                    "failures": [],
                    "observations": {"D01": answers, "D03": decisive},
                }
            },
        }

    def test_correct_unknown_is_preserved(self):
        before = self.report([{"id": "q1", "gold": "UNKNOWN", "state": "UNKNOWN", "correct": True}])
        after = self.report([{"id": "q1", "gold": "UNKNOWN", "state": "UNKNOWN", "correct": True}])
        result = compare(before, after)
        self.assertEqual(result["noul_unknown_retention"]["gold_unknown_questions"], 1)
        self.assertEqual(result["noul_unknown_retention"]["correct_before"], 1)
        self.assertEqual(result["noul_unknown_retention"]["correct_after"], 1)
        self.assertTrue(result["noul_unknown_retention"]["strict_retention_observed"])

    def test_unknown_regression_is_visible_even_when_overall_accuracy_is_unchanged(self):
        before = self.report([
            {"id": "unknown", "gold": "UNKNOWN", "state": "UNKNOWN", "correct": True},
            {"id": "false", "gold": False, "state": "TRUE", "correct": False},
        ])
        after = self.report([
            {"id": "unknown", "gold": "UNKNOWN", "state": "TRUE", "correct": False},
            {"id": "false", "gold": False, "state": "FALSE", "correct": True},
        ])
        result = compare(before, after)
        self.assertEqual(result["answer_correct"], {"before": 1, "after": 1})
        self.assertEqual(
            result["noul_unknown_retention"]["regressed_question_ids"],
            ["unknown"],
        )
        self.assertFalse(result["noul_unknown_retention"]["strict_retention_observed"])

    def test_recovering_an_unknown_does_not_count_as_regression(self):
        before = self.report([{"id": "q1", "gold": "UNKNOWN", "state": "TRUE", "correct": False}])
        after = self.report([{"id": "q1", "gold": "UNKNOWN", "state": "UNKNOWN", "correct": True}])
        result = compare(before, after)
        self.assertEqual(result["noul_unknown_retention"]["recovered_question_ids"], ["q1"])
        self.assertEqual(result["noul_unknown_retention"]["regressed_question_ids"], [])
        self.assertTrue(result["noul_unknown_retention"]["strict_retention_observed"])


class ScorePairedRetentionTests(unittest.TestCase):
    @staticmethod
    def report(predictions):
        report = NoulUnknownRetentionTests.report([
            {"id": key, "gold": True, "state": "TRUE", "correct": False}
            for key in predictions
        ])
        part = report["partitions"]["regression"]
        for row in part["observations"]["D01"]:
            row.update(primitive="score", gold_answer=2.0,
                       answer=predictions[row["id"]], predicted_state=None)
        return report

    def test_average_improvement_cannot_hide_individual_error_increase(self):
        before = self.report({"a": 0.5, "b": 1.9})
        after = self.report({"a": 1.8, "b": 1.8})
        result = compare(before, after)
        self.assertLess(result["score_error_metrics"]["after"]["overall"]["mae"],
                        result["score_error_metrics"]["before"]["overall"]["mae"])
        retention = result["score_paired_retention"]
        self.assertEqual(retention["worsened_question_ids"], ["b"])
        self.assertEqual(retention["improved_question_ids"], ["a"])
        self.assertFalse(retention["strict_retention_observed"])

    def test_coverage_swap_is_visible_at_question_level(self):
        result = compare(self.report({"a": 1.0, "b": None}),
                         self.report({"a": None, "b": 1.0}))
        retention = result["score_paired_retention"]
        self.assertEqual(retention["lost_resolution_question_ids"], ["a"])
        self.assertEqual(retention["gained_resolution_question_ids"], ["b"])
        self.assertFalse(retention["strict_retention_observed"])


if __name__ == "__main__":
    unittest.main()
