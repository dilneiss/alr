"""C97 ranking/acceptance diagnostics and conservative calibration regressions."""
import copy
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_lexical_anchor_c97 as lexical
import v9_9_3_seed_dispersion_c97 as dispersion


def case(i, top, resolved, gold="g", missing=False):
    return dict(id=str(i), query_sha256="q"+str(i), candidate_sha256="pool"+str(i),
                gold=gold, ranking_top_10=[{"label":top}], resolved=resolved,
                abstained=not resolved, prediction=top if resolved else None,
                absent_gold=missing)


def capture(rows, missing=()):
    return {"banking77":{"cases":{"id":list(rows),"missing":list(missing)}}}


class SeedDispersionTests(unittest.TestCase):
    def test_separates_acceptance_from_rank(self):
        a=capture([case(1,"g",True),case(2,"g",False),case(3,"x",False)])
        b=capture([case(1,"g",False),case(2,"g",False),case(3,"x",True)])
        r=dispersion.paired_diagnostics([a,b],"banking77")
        self.assertEqual(r["mean_pairwise_top1_agreement"],1)
        self.assertEqual(r["counts"]["correct_top1_mixed_acceptance"],1)
        self.assertEqual(r["counts"]["correct_top1_all_abstained"],1)
        self.assertEqual(r["counts"]["none_top1_correct"],1)
        self.assertIsNone(r["missing_false_accept_any_seed"])
        self.assertEqual(r["missing_far_by_seed"],[None,None])

    def test_pool_change_or_gold_change_rejected(self):
        a=capture([case(1,"g",True)])
        for field,value in (("candidate_sha256","different"),("gold","different")):
            b=copy.deepcopy(a)
            b["banking77"]["cases"]["id"][0][field]=value
            with self.subTest(field=field), self.assertRaises(ValueError):
                dispersion.paired_diagnostics([a,b],"banking77")

    def test_inconsistent_acceptance_and_duplicate_case_rejected(self):
        row=case(1,"g",True)
        row["abstained"]=True
        with self.assertRaises(ValueError): dispersion.index([row])
        row=case(1,"g",True)
        with self.assertRaises(ValueError): dispersion.index([row,row])

    def test_missing_cases_do_not_erase_false_accepts(self):
        a=capture([case(1,"g",True)],[case(2,"x",True,missing=True)])
        b=capture([case(1,"g",True)],[case(2,"x",False,missing=True)])
        r=dispersion.paired_diagnostics([a,b],"banking77")
        self.assertEqual(r["missing_false_accept_any_seed"],1)
        self.assertEqual(r["missing_false_accept_all_seeds"],0)
        self.assertEqual(r["missing_far_by_seed"],[1.,0.])


class LexicalAnchorTests(unittest.TestCase):
    def test_no_policy_abstains_all_without_imputing_accuracy(self):
        rows=[{"kind":"present","correct":True,"score":.9,"margin":.3},
              {"kind":"missing","correct":False,"score":.8,"margin":.3}]
        m=lexical.metrics(rows,None)
        self.assertEqual(m["top1"],1)
        self.assertEqual(m["correct_resolution"],0)
        self.assertIsNone(m["selective_accuracy"])
        self.assertEqual(m["negatives"]["missing"]["far"],0)

    def test_feature_blend_endpoints(self):
        x=np.array([[.1,.2,.3,.4]])
        for w,expected in (((0,0),.1),((1,0),.2),((0,1),.3),((1,1),.4)):
            self.assertAlmostEqual(float(lexical.blend(x,w)[0]),expected)

    def test_common_policy_rejects_unsafe_domain(self):
        # Positive and missing examples have identical scores, so every
        # policy accepting any positive also accepts every negative.
        def episodes():
            rows=[]
            for i in range(12):
                r={"id":str(i),"text":"query "+str(i)}
                x=np.array([[.8]*4,[.2]*4])
                rows.append((r,"present",["g","x"],0,x))
                rows.append((r,"missing",["x","y"],-1,x))
            return rows
        p=lexical.select({"banking77":episodes(),"clinc150":episodes()})
        self.assertIsNone(p["cutoff"])
        self.assertEqual(p["feasible_policies"],0)

    def test_fusion_rejects_mismatched_query(self):
        rows=[{"kind":"present","text_sha256":"a","gold":"g","ranking":["g","x"]}]
        with self.assertRaises(ValueError):
            lexical.fixed_fusion(rows,capture([case(1,"g",True)]),"banking77")


if __name__=="__main__":
    unittest.main()
