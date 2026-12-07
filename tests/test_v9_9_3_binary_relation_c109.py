"""C109 closed-state control inventory tests."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_binary_relation_c109 as c109


class BinaryRelationControlsTests(unittest.TestCase):
    def test_balanced_family_and_expected_labels(self):
        rows = c109.cases()
        self.assertEqual(len(rows), 36)
        self.assertEqual(len({r["id"] for r in rows}), 36)
        self.assertEqual(sum(r["expected_conflict"] for r in rows), 12)
        for r in rows:
            self.assertEqual(r["expected_conflict"], r["variant"] in ("explicit", "complement"))
            self.assertNotIn("expected_conflict", r["request"])

    def test_textual_subject_control_keeps_metadata_scope(self):
        for r in c109.cases():
            if r["variant"] == "different_subject":
                a, b = r["request"]["evidence"]
                self.assertEqual(a["subject_id"], b["subject_id"])
                self.assertIn("backup", b["excerpt"])


if __name__ == "__main__":
    unittest.main()
