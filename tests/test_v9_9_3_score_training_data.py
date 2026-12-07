import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_score_training_data import clean_score_rows, contextual_variants


def row(text, label=0, levels=None, **extra):
    return dict(text=text, levels=levels or ["low", "high"], gold_level=label, **extra)


class StableRng:
    def permutation(self, n):
        return range(n)


class TrainingDataTests(unittest.TestCase):
    def test_duplicate_and_conflicting_inputs(self):
        records = [row("ambiguous"), row("ambiguous", 1), row("ambiguous"), row("clean"), row("clean"), row("ignored", abstain=True)]
        clean, quarantined, duplicates = clean_score_rows(records)
        self.assertEqual([r["text"] for r in clean], ["clean"])
        self.assertEqual(quarantined[0]["labels"], [0, 1])
        self.assertEqual(quarantined[0]["rows"], 3)
        self.assertEqual(duplicates, 1)

    def test_invalid_labels_fail_closed(self):
        for label in (True, 2, -1, "0"):
            with self.assertRaises(ValueError):
                clean_score_rows([row("bad", label)])

    def test_context_invariance_uses_only_other_training_rubric(self):
        target = row("Target evidence")
        same = row("Same rubric distractor")
        other = row("Archive evidence", levels=["warm", "cold"])
        out = contextual_variants(target, [target, same, other], StableRng(), lambda s: len(s.split()), 64)
        self.assertEqual(len(out), 2)
        self.assertTrue(all(target["text"] in x and other["text"] in x for x in out))
        self.assertTrue(all("Same rubric distractor" not in x for x in out))
        self.assertTrue(out[0].startswith("Target case:"))
        self.assertTrue(out[1].startswith("Unrelated archived case:"))
        self.assertEqual(contextual_variants(target, [target, other], StableRng(), lambda s: 64, 64), [])


if __name__ == "__main__":
    unittest.main()
