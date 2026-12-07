"""C107 paired regression/contradiction diagnostic regressions."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
import v9_9_3_decisions_regression_c107 as c107


def answer(status="resolved", value=1):
    return dict(status=status,answer=value,probabilities={"1":1.} if status=="resolved" else {})


def capture(a):
    return {"records":[{"scenario_id":"case","response":{"answers":{"q":a}}}]}


class DecisionsRegressionTests(unittest.TestCase):
    def test_controls_are_matched_by_family_and_no_label_in_request(self):
        rows=c107.control_inventory()
        self.assertEqual(len(rows),36)
        self.assertEqual(sum(r["expected_conflict"] for r in rows),12)
        self.assertEqual(len({r["id"] for r in rows}),36)
        for r in rows:
            self.assertNotIn("expected_conflict",r["request"])
            self.assertEqual(len(r["request"]["evidence"]),2)

    def test_exact_accuracy_not_replaced_by_abstention(self):
        items=[dict(id="case",questions={"q":{"type":"score"}},gold={"q":{"gold_answer":1}})]
        m=c107.paired(items,capture(answer()),capture(answer("conflicting_evidence",None)))
        s=m["by_primitive"]["score"]
        self.assertEqual(s["before_correct"],1)
        self.assertEqual(s["after_correct"],0)
        self.assertEqual(s["new_conflicts_previously_correct"],1)
        self.assertEqual(s["correct_lost"],1)
        self.assertEqual(s["probability_changes"],1)

    def test_unrelated_family_does_not_hide_false_veto(self):
        rows=[dict(expected_conflict=expected,variant=variant,
                   before={"response":{"answers":{"score":answer()}}},
                   after={"response":{"answers":{"score":answer("conflicting_evidence",None)}}})
              for expected,variant in ((True,"explicit"),(False,"foreign"))]
        m=c107.control_summary(rows)
        self.assertEqual(m["all"]["after"]["true_conflict"],1)
        self.assertEqual(m["all"]["after"]["false_veto"],1)
        self.assertEqual(m["foreign"]["after"]["false_veto"],1)


if __name__=="__main__":
    unittest.main()
