"""C110 Portuguese scope-control inventory regression."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_portuguese_relation_c110 as c110


class PortugueseControlsTests(unittest.TestCase):
    def test_balanced_controls_and_explicit_negation(self):
        rows = c110.cases()
        self.assertEqual(len(rows), 36)
        self.assertEqual(sum(r["expected_conflict"] for r in rows), 12)
        for row in rows:
            self.assertNotIn("expected_conflict", row["request"])
            self.assertIn("não", row["request"]["questions"]["score"]["criteria"][0])

    def test_prior_controls_are_separate(self):
        self.assertFalse({r["id"] for r in c110.cases()} & {r["id"] for r in c110.prior_modality_cases()})


if __name__ == "__main__":
    unittest.main()
