import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_compare_recaptures_c123 import distinct_sources, pair


class CompareRecapturesTests(unittest.TestCase):
    def setUp(self):
        self.rows = [dict(id="a", gold="x", query_sha256="a", prediction="x", abstained=False),
                     dict(id="b", gold="y", query_sha256="b", prediction="x", abstained=True)]

    def test_order_invariant_and_counts_changes(self):
        self.assertEqual(pair(self.rows, self.rows[::-1])["changed"], 0)
        after = copy.deepcopy(self.rows)
        after[0]["abstained"] = True
        after[1]["prediction"] = "y"
        self.assertEqual(pair(self.rows, after)["changed"], 2)

    def test_rejects_identity_drift(self):
        for field in ("gold", "query_sha256"):
            after = copy.deepcopy(self.rows)
            after[0][field] = "different"
            with self.assertRaisesRegex(ValueError, "identity changed"):
                pair(self.rows, after)

    def test_rejects_bad_inventory_and_type(self):
        with self.assertRaisesRegex(ValueError, "duplicate"):
            pair(self.rows, self.rows + self.rows[:1])
        with self.assertRaisesRegex(ValueError, "inventory changed"):
            pair(self.rows, self.rows[:1])
        after = copy.deepcopy(self.rows)
        after[0]["abstained"] = 0
        with self.assertRaisesRegex(ValueError, "invalid abstention"):
            pair(self.rows, after)

    def test_historical_snapshot_must_be_explicit_and_distinct(self):
        self.assertEqual(distinct_sources("a" * 64, "b" * 64), "a" * 64)
        for old in (None, "abc", "g" * 64, "A" * 64):
            with self.assertRaisesRegex(ValueError, "invalid historical"):
                distinct_sources(old, "b" * 64)
        with self.assertRaisesRegex(ValueError, "not a distinct"):
            distinct_sources("b" * 64, "b" * 64)
