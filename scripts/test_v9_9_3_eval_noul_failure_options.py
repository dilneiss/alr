"""Inventory integrity tests for the Noul failure-family diagnostic."""
import unittest

from v9_9_3_eval_noul_failure_options import FAMILIES, inventory


class NoulFailureOptionsInventoryTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cases = list(inventory())
        cls.cases = {case["id"]: case for case in cases}
        cls.original_count = len(cases)

    def test_inventory_has_four_complete_unique_families(self):
        self.assertEqual(len(FAMILIES), 4)
        self.assertEqual(self.original_count, 36)
        self.assertEqual(len(self.cases), 36)
        self.assertTrue(all(len(family["variants"]) == 9 for family in FAMILIES))

    def test_every_case_exercises_all_three_decision_primitives(self):
        for case in self.cases.values():
            self.assertEqual(set(case["request"]["questions"]), {"noul", "choice", "score"})
            self.assertEqual(set(case["gold"]), {"noul", "choice", "score"})

    def test_expired_certificate_is_a_supported_negative(self):
        case = self.cases["certificate_status_en_expired"]
        self.assertEqual(case["gold"]["noul"], "FALSE")
        self.assertIn("expired", case["request"]["evidence"][0]["excerpt"])
        self.assertIn("no longer active", case["request"]["evidence"][0]["excerpt"])

    def test_device_origin_paraphrase_preserves_positive_and_negative_pairs(self):
        positive = self.cases["device_origin_pt_performed_paraphrase"]
        negative = self.cases["device_origin_pt_performed_denial"]
        self.assertEqual(positive["gold"]["noul"], "TRUE")
        self.assertEqual(negative["gold"]["noul"], "FALSE")
        self.assertIn("nunca visto", positive["request"]["evidence"][0]["excerpt"])

    def test_beneficiary_history_requires_recurrence_semantics(self):
        positive = self.cases["beneficiary_recurrence_pt_repeated_history"]
        negative = self.cases["beneficiary_recurrence_pt_no_prior_history"]
        self.assertEqual(positive["gold"]["noul"], "TRUE")
        self.assertEqual(negative["gold"]["noul"], "FALSE")

    def test_exact_cardinality_and_open_world_controls_are_distinct(self):
        single = self.cases["settlement_cardinality_en_exact_single"]
        unqualified = self.cases["settlement_cardinality_en_unqualified_single"]
        other_reference = self.cases["settlement_cardinality_en_other_reference"]
        self.assertEqual(single["gold"]["noul"], "FALSE")
        self.assertEqual(unqualified["gold"]["noul"], "UNKNOWN")
        self.assertEqual(other_reference["gold"]["noul"], "UNKNOWN")

    def test_all_open_world_counterexamples_remain_unknown(self):
        for family in FAMILIES:
            for variant, _excerpt, _choice, noul in family["variants"]:
                if variant in {"other_subject", "other_certificate", "other_history_subject",
                               "other_role", "other_reference", "other_status", "conditional",
                               "question", "reported_question"}:
                    case = self.cases[f'{family["id"]}_{variant}']
                    self.assertEqual(noul, "UNKNOWN", case["id"])
                    self.assertEqual(case["gold"]["noul"], "UNKNOWN", case["id"])


if __name__ == "__main__":
    unittest.main()
