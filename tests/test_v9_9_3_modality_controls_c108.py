"""C108 bilingual control inventory regression."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_modality_controls_c108 as c108
import v9_9_3_decisions_regression_c107 as c107


class ModalityControlsTests(unittest.TestCase):
    def test_matched_families_do_not_overlap_c107(self):
        rows = c108.cases()
        self.assertEqual(len(rows), 24)
        self.assertEqual(sum(r["expected_conflict"] for r in rows), 6)
        self.assertFalse({r["family"] for r in rows} & {r["family"] for r in c107.control_inventory()})
        for row in rows:
            self.assertNotIn("expected_conflict", row["request"])
            self.assertEqual(len(row["request"]["evidence"]), 2)

    def test_only_explicit_opposite_assertions_are_labeled_conflicts(self):
        for row in c108.cases():
            self.assertEqual(row["expected_conflict"], row["variant"] == "explicit")


if __name__ == "__main__":
    unittest.main()
