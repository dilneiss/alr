import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_support_diagnostics_c115 import diagnostics


class SupportDiagnosticsTests(unittest.TestCase):
    def setUp(self):
        answers = [dict(id=str(i), status="resolved" if i < 2 else "abstained",
                        primitive="score", correct=i == 0, gold_answer=1, answer=1 if i == 0 else 0,
                        cited_evidence_ids=["e"] if i == 0 else []) for i in range(240)]
        decisive = [dict(id=r["id"], decisive_evidence_ids=["e"],
                         cited_evidence_ids=r["cited_evidence_ids"]) for r in answers]
        self.observations = {"D01": answers, "D03": decisive}

    def test_diagnostic_does_not_qualify_support(self):
        report = diagnostics(self.observations)
        self.assertEqual(report["totals"]["resolved"], 2)
        self.assertEqual(report["totals"]["wrong_exact_answer"], 1)
        self.assertEqual(report["uncited_resolved_lower_bound"], 0.5)
        self.assertIsNone(report["D05"]["measured"])
        self.assertIsNone(report["D05"]["passed"])

    def test_rejects_incomplete_or_mismatched_inventories(self):
        for mutation in ("missing", "duplicate", "citations"):
            data = copy.deepcopy(self.observations)
            if mutation == "missing":
                data["D01"].pop()
            elif mutation == "duplicate":
                data["D03"][1]["id"] = data["D03"][0]["id"]
            else:
                data["D03"][0]["cited_evidence_ids"] = []
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                diagnostics(data)

    def test_no_resolved_answers_is_not_a_zero_rate(self):
        for row in self.observations["D01"]:
            row["status"] = "abstained"
        with self.assertRaisesRegex(ValueError, "no resolved answers"):
            diagnostics(self.observations)
