import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_score_subject_c120 import controls, explicit_subject, explicit_mismatch, predictions, summarize


class ScoreSubjectTests(unittest.TestCase):
    def test_inventory(self):
        cases = list(controls())
        self.assertEqual(len(cases), len({c[0] for c in cases}))
        self.assertEqual(len(cases), 96)
        self.assertEqual(sum(c[2] is not None for c in cases), 72)

    def test_closed_grammar_and_normalization(self):
        self.assertEqual(explicit_subject("O sensor térmico não está ativo."), "sensor termico")
        self.assertEqual(explicit_subject("The exhaust valve is not open."), "exhaust valve")
        for text in ("It is open.", "The valve is in the open position.", "The valve and pump are open.",
                     "The valve is open. The pump is closed."):
            self.assertIsNone(explicit_subject(text))

    def test_scope_controls(self):
        for cid, req, _ in controls():
            q = dict(documents=[dict(evidence_id=e["id"]) for e in req["evidence"]])
            self.assertEqual(explicit_mismatch(req, q), "/foreign/" in cid, cid)
            self.assertFalse(explicit_mismatch(req, dict(documents=[])))
            undeclared = copy.deepcopy(req)
            undeclared.pop("subject")
            self.assertFalse(explicit_mismatch(undeclared, q))

    def test_suppression_never_rewrites_or_revives(self):
        cid, req, _ = next(c for c in controls() if "/foreign/" in c[0])
        q = dict(action_authorized=False, token_budget=62, baseline_status="resolved",
                 joined=dict(tokens=8, abstained=False, level=1),
                 relation_budget=dict(status="no_full_supporting_relation"),
                 documents=[dict(evidence_id=e["id"]) for e in req["evidence"]])
        self.assertEqual(predictions(req, q), dict(baseline=1, full_support=None, explicit_subject=None))
        for status in ("abstained", "conflicting_evidence"):
            q["baseline_status"] = status
            self.assertTrue(all(v is None for v in predictions(req, q).values()))

    def test_summary_rejects_changed_answer(self):
        rows = [dict(id=cid, gold=gold, predictions=dict(baseline=gold, full_support=gold, explicit_subject=gold))
                for cid, _, gold in controls()]
        self.assertEqual(summarize(rows)["explicit_subject"]["positive_correct"], 72)
        rows[0]["predictions"]["explicit_subject"] = 1-rows[0]["gold"]
        with self.assertRaisesRegex(ValueError, "changed prediction"):
            summarize(rows)
