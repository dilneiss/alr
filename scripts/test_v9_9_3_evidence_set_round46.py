"""Check the annotation coverage contract without accessing datasets."""
import unittest

from v9_9_3_train_evidence_set_round46 import complete_set, merge_ranges


class EvidenceSetTests(unittest.TestCase):
    def test_alternative_rationales_are_not_jointly_required(self):
        alternatives = [[(10, 20)], [(50, 60), (90, 100)]]
        self.assertTrue(complete_set([(5, 25)], alternatives))
        self.assertTrue(complete_set([(45, 65), (85, 105)], alternatives))
        self.assertFalse(complete_set([(45, 65)], alternatives))

    def test_overlapping_windows_collectively_cover_span(self):
        self.assertTrue(complete_set([(0, 15), (12, 30)], [[(5, 25)]]))
        self.assertFalse(complete_set([(0, 15), (16, 30)], [[(5, 25)]]))

    def test_unrelated_range_does_not_supply_missing_evidence(self):
        self.assertFalse(complete_set([(0, 30), (100, 120)], [[(4, 12), (55, 60)]]))

    def test_duplicate_windows_do_not_double_count_coverage(self):
        self.assertEqual(merge_ranges([(5, 15), (5, 15), (10, 20)]), [[5, 20]])

    def test_invalid_range_is_rejected(self):
        with self.assertRaises(ValueError):
            merge_ranges([(5, 5)])


if __name__ == "__main__":
    unittest.main()
