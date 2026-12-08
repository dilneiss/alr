"""Gold-inventory integrity tests for the Choice conditional-rule diagnostic."""
import unittest

from v9_9_3_eval_choice_rule_scope import inventory


class ChoiceRuleScopeInventoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cases = list(inventory())
        cls.cases = {case["id"]: case for case in cases}
        cls.original_count = len(cases)

    def test_inventory_is_complete_and_unique(self):
        self.assertEqual(self.original_count, 11)
        self.assertEqual(len(self.cases), 11)

    def test_untriggered_refund_rule_is_contextual(self):
        case = self.cases["choice_refund_rule_not_triggered"]
        gold = case["gold"]["choice"]
        self.assertEqual(gold["gold_answer"], "explain_charge")
        self.assertEqual(gold["gold_polarity"]["ev_policy"], "contextual")
        self.assertNotIn("ev_policy", gold["decisive_evidence"])
        self.assertIn("Exactly one settled authorization", case["evidence"]["ev_ledger"]["excerpt"])

    def test_triggered_refund_rule_requires_two_settlements(self):
        case = self.cases["choice_refund_rule_triggered"]
        gold = case["gold"]["choice"]
        self.assertEqual(gold["gold_answer"], "duplicate_refund")
        self.assertEqual(gold["gold_polarity"]["ev_policy"], "supporting")
        self.assertIn("ev_policy", gold["decisive_evidence"])
        self.assertIn("Exactly two settled authorizations", case["evidence"]["ev_ledger"]["excerpt"])

    def test_consistent_contract_does_not_trigger_reconciliation(self):
        case = self.cases["choice_contract_terms_consistent"]
        gold = case["gold"]["choice"]
        self.assertEqual(gold["gold_answer"], "standard_renewal")
        self.assertEqual(gold["gold_polarity"]["ev_policy"], "contextual")
        self.assertNotIn("ev_policy", gold["decisive_evidence"])

    def test_conflicting_contract_triggers_reconciliation(self):
        case = self.cases["choice_contract_terms_conflict"]
        gold = case["gold"]["choice"]
        self.assertEqual(gold["gold_answer"], "legal_reconciliation")
        self.assertEqual(gold["gold_polarity"]["ev_policy"], "supporting")
        self.assertIn("ev_policy", gold["decisive_evidence"])
        self.assertIn("six months", case["evidence"]["ev_addendum"]["excerpt"])

    def test_expired_certification_is_covered_by_policy(self):
        case = self.cases["choice_vendor_expired_certification"]
        gold = case["gold"]["choice"]
        self.assertEqual(gold["gold_answer"], "manual_security_review")
        self.assertIn("expired", case["evidence"]["ev_attestation"]["excerpt"])
        self.assertIn("expired", case["evidence"]["ev_policy"]["excerpt"])
        self.assertEqual(gold["gold_polarity"]["ev_policy"], "supporting")

    def test_new_beneficiary_without_device_risk_is_manual_review(self):
        case = self.cases["choice_pix_new_beneficiary_only"]
        gold = case["gold"]["choice"]
        self.assertEqual(gold["gold_answer"], "revisao_manual")
        self.assertEqual(gold["gold_polarity"]["ev_device"], "contextual")
        self.assertEqual(gold["gold_polarity"]["ev_policy"], "contextual")
        self.assertEqual(gold["decisive_evidence"], ["ev_beneficiary"])

    def test_gold_references_only_known_evidence_and_polarities(self):
        allowed = {"supporting", "contradicting", "contextual", "conflicting"}
        for case in self.cases.values():
            gold = case["gold"]["choice"]
            evidence_ids = set(case["evidence"])
            self.assertTrue(set(gold["gold_polarity"]).issubset(evidence_ids))
            self.assertTrue(set(gold["decisive_evidence"]).issubset(evidence_ids))
            self.assertTrue(set(gold["gold_polarity"].values()).issubset(allowed))
            for item in case["request"]["evidence"]:
                self.assertEqual(item["subject_id"], case["request"]["subject"]["id"])


if __name__ == "__main__":
    unittest.main()
