import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_relation_training_data import build, fingerprint


class ControlledRelationTests(unittest.TestCase):
    def test_family_disjoint_and_deterministic(self):
        train, held = build("train"), build("holdout")
        self.assertEqual((len(train), len(held)), (672, 224))
        self.assertFalse({r["family"] for r in train} & {r["family"] for r in held})
        self.assertEqual(fingerprint(train), fingerprint(build("train")))
        self.assertNotEqual(fingerprint(train), fingerprint(held))
        self.assertEqual({r["language"] for r in train}, {"en", "pt"})
        self.assertEqual({r["label"] for r in train}, {0, 1, 2})

    def test_counterfactual_labels_and_no_conflicting_pairs(self):
        rows = build("train") + build("holdout")
        pairs = {}
        for r in rows:
            key = (r["state"], r["proposition"])
            self.assertNotIn(key, pairs)
            pairs[key] = r["label"]
            if r["kind"] in ("different_entity", "different_entity_negated", "missing_predicate", "conditional", "uncertain", "multi_entity"):
                self.assertEqual(r["label"], 1)
            if r["kind"] in ("negation", "negated_hypothesis", "coordinated_negation", "multi_entity_negation"):
                self.assertEqual(r["label"], 2)
        self.assertEqual(len(Counter(r["kind"] for r in rows)), 14)


if __name__ == "__main__":
    unittest.main()
