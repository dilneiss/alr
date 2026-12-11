import unittest

from compare_kit_noul_round109 import audit_docs, noul_metrics


def row(app, question, primitive, expected, predicted, correct, abstained, confidence,
        strategy=None, evidence_state=None, probabilities=None):
    return {
        "app": app,
        "category": "synthetic",
        "question": question,
        "primitive": primitive,
        "expected": expected,
        "predicted": predicted,
        "correct": correct,
        "abstained": abstained,
        "confidence": confidence,
        "probabilities": probabilities or {},
        "strategy": strategy,
        "evidence_state": evidence_state,
    }


def document(records, partition="dev"):
    return {
        "partition": partition,
        "invariants": "ok",
        "dataset_sha256": "catalog-hash",
        "engine_version": "engine-r1",
        "raw": {
            "records": records,
            "calibration": {"ece": 0.1},
        },
    }


class NoulRound109AuditTests(unittest.TestCase):
    def test_metrics_separate_abstention_false_positive_and_brier(self):
        records = [
            row("a", "positive", "noul", True, 0.9, True, False, 0.9,
                "predicate", "affirmative"),
            row("a", "false-positive", "noul", False, 0.8, False, False, 0.8,
                "predicate", "affirmative"),
            row("a", "unknown", "noul", True, 0.5, False, True, 0.5,
                "abstain", "insufficient"),
        ]
        metrics = noul_metrics(records)
        self.assertEqual(metrics["correct"], 1)
        self.assertEqual(metrics["incorrect_decided"], 1)
        self.assertEqual(metrics["abstentions"], 1)
        self.assertEqual(metrics["false_positive"], 1)
        self.assertEqual(metrics["false_negative"], 0)
        self.assertAlmostEqual(metrics["coverage"], 2 / 3)
        self.assertAlmostEqual(metrics["brier_all_raw"], 0.3)
        self.assertEqual(metrics["evidence_states"]["insufficient"], 1)

    def test_paired_audit_allows_only_noul_changes_and_counts_recovery(self):
        choice = row("a", "c", "choice", "x", "x", True, False, 1.0,
                     probabilities={"x": 1.0})
        score = row("a", "s", "score", 2, 2.0, True, False, 0.8)
        old_noul = row("a", "n", "noul", False, 0.5, False, True, 0.5,
                       "old", "insufficient")
        new_noul = row("a", "n", "noul", False, 0.08, True, False, 0.92,
                       "structured", "negative")
        result = audit_docs(
            document([choice, score, old_noul]),
            document([choice, score, new_noul]),
        )
        self.assertEqual(result["recovered"], 1)
        self.assertEqual(result["regressed"], 0)
        self.assertEqual(result["resolved_abstentions"], 1)
        self.assertTrue(result["choice_unchanged"])
        self.assertTrue(result["score_unchanged"])

    def test_choice_regression_is_rejected(self):
        old_choice = row("a", "c", "choice", "x", "x", True, False, 1.0,
                         probabilities={"x": 1.0})
        new_choice = row("a", "c", "choice", "x", "y", False, False, 1.0,
                         probabilities={"x": 0.0, "y": 1.0})
        noul = row("a", "n", "noul", True, 0.9, True, False, 0.9)
        with self.assertRaisesRegex(ValueError, "non-Noul regression"):
            audit_docs(document([old_choice, noul]), document([new_choice, noul]))

    def test_noul_regression_is_rejected(self):
        choice = row("a", "c", "choice", "x", "x", True, False, 1.0,
                     probabilities={"x": 1.0})
        old_noul = row("a", "n", "noul", True, 0.9, True, False, 0.9)
        new_noul = row("a", "n", "noul", True, 0.1, False, False, 0.9)
        with self.assertRaisesRegex(ValueError, "Noul exact regressions"):
            audit_docs(document([choice, old_noul]), document([choice, new_noul]))

    def test_validation_partition_is_rejected(self):
        noul = row("a", "n", "noul", True, 0.9, True, False, 0.9)
        with self.assertRaisesRegex(ValueError, "development-only"):
            audit_docs(document([noul], partition="validation"), document([noul]))


if __name__ == "__main__":
    unittest.main()
