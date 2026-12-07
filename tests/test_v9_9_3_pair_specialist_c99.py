"""C99 inventory and safety screen regressions."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
import v9_9_3_pair_specialist_c99 as c99


class PairSpecialistTests(unittest.TestCase):
    def test_gold_removed_inventory_preserves_order_and_query(self):
        labels=["a","b","c"]
        rows=[dict(id="q1",text="query",label="b",is_oos=False)]
        desc={"banking77":{label:{"primary":label+" primary","paraphrase":label+" paraphrase"} for label in labels}}
        result=c99.groups({"banking77":(labels,rows)},desc,"cal")
        self.assertEqual(len(result),4)
        for i in (0,2):
            p,n=result[i:i+2]
            self.assertEqual(p["gold"],1)
            self.assertEqual(n["gold"],-1)
            self.assertEqual(n["query"],p["query"])
            self.assertEqual(n["candidates"],[p["candidates"][0],p["candidates"][2]])

    def test_duplicate_descriptions_rejected(self):
        labels=["a","b"]
        rows=[dict(id="q",text="query",label="a",is_oos=False)]
        desc={"banking77":{l:{"primary":"same","paraphrase":l} for l in labels}}
        with self.assertRaisesRegex(ValueError,"duplicate candidate descriptions"):
            c99.groups({"banking77":(labels,rows)},desc,"cal")

    def test_train_pool_is_class_balanced(self):
        labels=[f"c{i}" for i in range(16)]
        rows=[dict(id=f"{l}:{i}",text=f"query {l} {i}",label=l,is_oos=False) for l in labels for i in range(5)]
        desc={"banking77":{l:{"primary":l+" primary","paraphrase":l+" paraphrase"} for l in labels}}
        out=c99.groups({"banking77":(labels,rows)},desc,"train")
        self.assertEqual(len(out),16*4*2)
        self.assertTrue(all(len(r["candidates"])==15 if r["gold"]>=0 else len(r["candidates"])==14 for r in out))
        self.assertEqual(len(set(r["id"] for r in out)),len(out))

    def test_abstention_does_not_count_as_correct_resolution(self):
        rows=[dict(domain="banking77",surface="primary",gold=0,kind="present"),
              dict(domain="banking77",surface="primary",gold=-1,kind="missing")]
        data={"rows":[dict(winner="00000000",accepted=False),dict(winner="00000000",accepted=True)]}
        m=c99.summarize(rows,data)["banking77:primary"]
        self.assertEqual(m["top1"],1)
        self.assertEqual(m["correct_resolution"],0)
        self.assertIsNone(m["selective_accuracy"])
        self.assertEqual(m["negatives"]["missing"]["far"],1)


if __name__=="__main__":
    unittest.main()
