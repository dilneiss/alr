import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_quantity_regression_c113 import DATASET, derive_rows


class QuantityRegressionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.path = self.root / DATASET
        self.path.parent.mkdir(parents=True)
        self.gold = [dict(id=f"case-{i}", split="eval", task="noul_4state",
                          expected_state="TRUE", phenomena=["quantity"] if 64 <= i < 74 else [])
                     for i in range(78)]
        self.write_gold()
        self.raw = {"noul": {"cases": {"eval_78_4state": [
            dict(id=f"eval_78_4state:{i}", gold="TRUE", prediction="TRUE") for i in range(78)]}}}

    def write_gold(self):
        self.path.write_text("\n".join(json.dumps(r) for r in self.gold), encoding="utf-8")

    def test_registered_subset_preserves_wrong_prediction(self):
        self.raw["noul"]["cases"]["eval_78_4state"][64]["prediction"] = "FALSE"
        rows = derive_rows(self.root, self.raw)
        self.assertEqual(len(rows), 10)
        self.assertEqual(rows[0]["id"], "case-64")
        self.assertEqual(sum(r["gold"] == r["prediction"] for r in rows), 9)

    def test_rejects_missing_reordered_or_relabelled_raw_case(self):
        for mutation in ("missing", "reordered", "relabeled"):
            with self.subTest(mutation=mutation):
                raw = copy.deepcopy(self.raw)
                rows = raw["noul"]["cases"]["eval_78_4state"]
                if mutation == "missing":
                    rows.pop(0)
                elif mutation == "reordered":
                    rows[0], rows[1] = rows[1], rows[0]
                else:
                    rows[64]["gold"] = "FALSE"
                with self.assertRaises(ValueError):
                    derive_rows(self.root, raw)

    def test_rejects_incomplete_quantity_inventory(self):
        self.gold[64]["phenomena"] = []
        self.write_gold()
        with self.assertRaisesRegex(ValueError, "quantity inventory"):
            derive_rows(self.root, self.raw)

    def test_rejects_duplicate_registered_case(self):
        self.gold[1]["id"] = self.gold[0]["id"]
        self.write_gold()
        with self.assertRaisesRegex(ValueError, "duplicate registered case"):
            derive_rows(self.root, self.raw)
