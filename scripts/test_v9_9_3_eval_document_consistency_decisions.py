"""Gold-inventory checks for the document-consistency diagnostic."""
import unittest

from v9_9_3_eval_document_consistency_decisions import inventory


class DocumentConsistencyInventoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cases = list(inventory())
        cls.cases = {case["id"]: case for case in cases}
        cls.original_count = len(cases)

    def test_inventory_is_complete_and_unique(self):
        self.assertEqual(self.original_count, 6)
        self.assertEqual(len(self.cases), 6)

    def test_exact_agreement_is_true(self):
        case = self.cases["document_agreement_exact"]
        self.assertIs(case["gold"]["consistency"]["gold_answer"], True)
        self.assertEqual(
            case["gold"]["consistency"]["decisive_evidence"],
            ["ev_msa", "ev_addendum"],
        )

    def test_explicit_automatic_renewal_conflict_is_false(self):
        case = self.cases["document_agreement_mismatch"]
        self.assertIs(case["gold"]["consistency"]["gold_answer"], False)
        self.assertEqual(
            case["questions"]["consistency"]["proposition"],
            "Automatic renewal is consistent across the master agreement and the addendum",
        )
        self.assertIn("provides automatic renewal", case["evidence"]["ev_msa"])
        self.assertIn("specifies automatic renewal is disabled", case["evidence"]["ev_addendum"])
        self.assertEqual(
            case["gold"]["consistency"]["gold_polarity"],
            {"ev_msa": "supporting", "ev_addendum": "contradicting"},
        )

    def test_duration_mismatch_is_false(self):
        case = self.cases["document_agreement_duration_mismatch"]
        self.assertIs(case["gold"]["consistency"]["gold_answer"], False)
        self.assertIn("twelve months", case["evidence"]["ev_msa"])
        self.assertIn("six months", case["evidence"]["ev_addendum"])

    def test_wrong_subject_is_unknown(self):
        case = self.cases["document_agreement_subject_mismatch"]
        self.assertEqual(case["gold"]["consistency"]["gold_answer"], "UNKNOWN")
        evidence = case["request"]["evidence"]
        self.assertNotEqual(evidence[0]["subject_id"], evidence[1]["subject_id"])

    def test_untrusted_document_is_unknown(self):
        case = self.cases["document_agreement_untrusted_source"]
        self.assertEqual(case["gold"]["consistency"]["gold_answer"], "UNKNOWN")
        addendum = next(x for x in case["request"]["evidence"] if x["id"] == "ev_addendum")
        self.assertEqual(addendum["trust_tier"], "unverified")

    def test_ambiguous_third_document_prevents_unambiguous_proof(self):
        case = self.cases["document_agreement_ambiguous_third_source"]
        gold = case["gold"]["consistency"]
        self.assertEqual(gold["gold_answer"], "UNKNOWN")
        self.assertEqual(gold["decisive_evidence"], [])
        self.assertEqual(set(gold["gold_polarity"].values()), {"contextual"})


if __name__ == "__main__":
    unittest.main()
