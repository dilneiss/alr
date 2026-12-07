import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_score_relation_budget_c118 import controls, summarize


class ScoreRelationBudgetTests(unittest.TestCase):
    def test_control_inventory_and_reversal(self):
        rows = list(controls())
        self.assertEqual(len(rows), 24)
        self.assertEqual(len({row[0] for row in rows}), 24)
        for first, second in zip(rows[::2], rows[1::2]):
            self.assertEqual(first[2], second[2])
            self.assertEqual(first[1]["evidence"], list(reversed(second[1]["evidence"])))

    def test_counts_distinguish_budget_and_ordinal_accuracy(self):
        row = dict(expected="evaluated", result={"questions": {"q": dict(
            action_authorized=False, token_budget=62, baseline_status="resolved",
            joined=dict(tokens=100, level=0), relation_budget=dict(status="evaluated",
                selected=["target"], outcome=dict(tokens=5, level=0, abstained=False), action_authorized=False))}})
        result = summarize([row])
        self.assertEqual(result["legacy_overflow"], 1)
        self.assertEqual(result["candidate_evaluated"], 1)
        self.assertEqual(result["candidate_correct_anchor"], 0)
        self.assertEqual(result["matched_policy_status"], 1)
        altered = copy.deepcopy(row)
        altered["result"]["questions"]["q"]["relation_budget"]["selected"] = ["background"]
        with self.assertRaisesRegex(ValueError, "inventory mismatch"):
            summarize([altered])

    def test_rejects_refusal_with_outcome(self):
        row = dict(expected="conflict_veto", result={"questions": {"q": dict(
            action_authorized=False, token_budget=62, joined=dict(tokens=100),
            relation_budget=dict(status="conflict_veto", selected=[], outcome={"level": 1}, action_authorized=False))}})
        with self.assertRaisesRegex(ValueError, "refusal leaked inference"):
            summarize([row])
