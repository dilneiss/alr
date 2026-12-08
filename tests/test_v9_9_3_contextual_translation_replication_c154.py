import copy
import sys
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_contextual_translation_replication_c154 import partition,decision,DOMAINS

def group(d,i):
    s=f"{d} {i}"
    return dict(domain=d,label=str(i),descriptions={"primary":s+" first","paraphrase":s+" second"},queries=[{"id":str(i),"text":s+" query"}])

class ReplicationTests(unittest.TestCase):
    def setUp(self):
        self.previous={"inner-fit":[group(d,i) for d in DOMAINS for i in range(8)],
                       "inner-selection":[group(d,99) for d in DOMAINS]}
        self.holdout={d:2 for d in DOMAINS}

    def test_deterministic_disjoint_roles(self):
        roles=partition(self.previous,self.holdout)
        other=copy.deepcopy(self.previous);other["inner-fit"].reverse()
        self.assertEqual(roles,partition(other,self.holdout))
        self.assertEqual(len(roles["inner-selection"]),4)
        self.assertEqual(len(roles["inner-fit"]),12)
        self.assertTrue(all(g["label"]!="99" for groups in roles.values() for g in groups))

    def test_cross_class_collision_rejected(self):
        self.previous["inner-fit"][0]["queries"][0]["text"]=self.previous["inner-selection"][0]["queries"][0]["text"]
        with self.assertRaises(ValueError):partition(self.previous,self.holdout)

    def test_regression_veto(self):
        m={d+":"+v:dict(total=100,direct=70,fusion=75) for d in DOMAINS for v in ("primary","paraphrase")}
        self.assertTrue(decision(m)["diagnostic_pass"])
        m["banking77:primary"]["fusion"]=69
        self.assertFalse(decision(m)["diagnostic_pass"])
        self.assertFalse(decision(m)["teacher_eligible"])

if __name__=="__main__":
    unittest.main()
