import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_compare_decisions import compare, noul_outcome


def fixture(correct: bool) -> dict:
    return {
        "candidate_binding": "verified", "development_only": True,
        "candidate": {"sha256": "a" * 64},
        "partitions": {"regression": {
            "candidate_binding_verified": True, "questions": 1,
            "correct_answers": int(correct), "failures": [],
            "observations": {
                "D01": [{"id": "s/q", "primitive": "noul", "gold_answer": True,
                         "correct": correct, "predicted_state": "TRUE" if correct else "UNKNOWN"}],
                "D03": [{"id": "s/q", "decisive_evidence_ids": ["e"],
                         "cited_evidence_ids": ["e"] if correct else []}],
            },
        }},
    }


class CompareDecisionsTests(unittest.TestCase):
    def test_explicit_cross_candidate_requires_identical_runtime(self):
        left, right = fixture(False), fixture(True)
        right["candidate"]["sha256"] = "b" * 64
        pair = ("a" * 64, "b" * 64)
        for report in (left, right):
            report["source_snapshot_at_execution"] = "c" * 64
            report["executable"] = {"sha256": "d" * 64}
        result = compare(left, right, candidate_pair=pair)
        self.assertEqual(result["comparison_kind"], "cross_candidate_same_runtime")
        self.assertEqual(result["after_candidate_sha256"], pair[1])
        with self.assertRaisesRegex(ValueError, "candidate pair mismatch"):
            compare(left, right, candidate_pair=pair[::-1])
        right["executable"]["sha256"] = "e" * 64
        with self.assertRaisesRegex(ValueError, "identical executable"):
            compare(left, right, candidate_pair=pair)

    def test_pairs_recovered_answers_and_citations(self):
        result = compare(fixture(False), fixture(True))
        self.assertEqual(result["answer_transitions"], {"incorrect_to_correct": 1})
        self.assertEqual(result["recovered_question_ids"], ["s/q"])
        self.assertEqual(result["decisive_evidence"]["after"], {"found": 1, "slots": 1})
        self.assertFalse(result["formal_qualification"])

    def test_noul_outcomes_distinguish_errors_from_abstention(self):
        cases = [(True, "TRUE", "correct_true"), (False, "FALSE", "correct_false"),
                 ("UNKNOWN", "UNKNOWN", "correct_unknown"), (False, "TRUE", "false_positive"),
                 (True, "FALSE", "false_negative"), (True, "UNKNOWN", "missed_true"),
                 (False, "UNKNOWN", "missed_false"), ("UNKNOWN", "TRUE", "unsupported_true"),
                 ("UNKNOWN", "FALSE", "unsupported_false"), (True, "CONFLICTING_EVIDENCE", "unexpected_conflict")]
        for gold, state, expected in cases:
            with self.subTest(gold=gold, state=state):
                self.assertEqual(noul_outcome({"id": "q", "gold_answer": gold, "predicted_state": state}), expected)
        with self.assertRaisesRegex(ValueError, "unsupported Noul gold"):
            noul_outcome({"id": "q", "gold_answer": 1, "predicted_state": "TRUE"})
        with self.assertRaisesRegex(ValueError, "invalid Noul predicted"):
            noul_outcome({"id": "q", "gold_answer": True, "predicted_state": None})

    def test_false_positive_to_abstention_does_not_increase_accuracy(self):
        before, after = fixture(False), fixture(False)
        for report, state in ((before, "TRUE"), (after, "UNKNOWN")):
            row = report["partitions"]["regression"]["observations"]["D01"][0]
            row.update(gold_answer=False, predicted_state=state)
        result = compare(before, after)
        self.assertEqual(result["answer_transitions"], {"incorrect_to_incorrect": 1})
        self.assertEqual(result["noul_outcomes"]["transitions"], {"false_positive -> missed_false": 1})

    def test_rejects_changed_candidate_or_gold(self):
        baseline = fixture(False)
        altered = copy.deepcopy(baseline)
        altered["candidate"]["sha256"] = "b" * 64
        with self.assertRaisesRegex(ValueError, "candidate digest"):
            compare(baseline, altered)
        altered = copy.deepcopy(baseline)
        altered["partitions"]["regression"]["observations"]["D01"][0]["gold_answer"] = 1
        with self.assertRaisesRegex(ValueError, "gold inventory"):
            compare(baseline, altered)

    def test_evidence_loss_is_separated_by_answer_correctness(self):
        before, after = fixture(False), fixture(False)
        for report, cited in ((before, ["e", "e"]), (after, [])):
            part = report["partitions"]["regression"]
            part["observations"]["D03"][0]["cited_evidence_ids"] = cited
            part["observations"]["D01"].append({"id": "s/q2", "primitive": "noul", "gold_answer": True, "correct": True, "predicted_state": "TRUE"})
            part["observations"]["D03"].append({"id": "s/q2", "decisive_evidence_ids": ["f", "g"], "cited_evidence_ids": ["f"] if report is before else ["g"]})
            part["questions"] = 2
            part["correct_answers"] = 1
        strata = compare(before, after)["decisive_evidence_by_answer_transition"]
        self.assertEqual(strata["incorrect_to_incorrect"], {"questions": 1, "slots": 1, "before_found": 1, "after_found": 0, "lost": 1, "gained": 0})
        self.assertEqual(strata["correct_to_correct"], {"questions": 1, "slots": 2, "before_found": 1, "after_found": 1, "lost": 1, "gained": 1})

    def test_rejects_duplicate_question_or_forged_aggregate(self):
        baseline = fixture(False)
        altered = copy.deepcopy(baseline)
        rows = altered["partitions"]["regression"]["observations"]["D01"]
        rows.append(copy.deepcopy(rows[0]))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            compare(baseline, altered)
        altered = copy.deepcopy(baseline)
        altered["partitions"]["regression"]["correct_answers"] = 1
        with self.assertRaisesRegex(ValueError, "aggregate"):
            compare(baseline, altered)


if __name__ == "__main__":
    unittest.main()
