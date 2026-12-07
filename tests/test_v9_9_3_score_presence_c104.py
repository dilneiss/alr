"""C104 matched controls and conservative presence-screen tests."""
import sys
import unittest
from pathlib import Path
import numpy as np

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
import v9_9_3_score_presence_c104 as c104


class ScorePresenceTests(unittest.TestCase):
    def test_replacement_preserves_pool_size_and_position(self):
        e=dict(id="x",levels=["low","high"],documents=["a","target","b","c","d"],target=1,gold=0)
        p=[dict(text="target",levels=e["levels"]),dict(text="new",levels=["other","other high"])]
        neg=c104.controls([e],p)[0]
        self.assertEqual(neg["documents"],["a","new","b","c","d"])
        self.assertEqual(neg["target"],-1)
        self.assertEqual(neg["gold"],-1)
        self.assertEqual(e["documents"][1],"target")

    def test_never_reuses_target_or_existing_document(self):
        e=dict(id="x",levels=["low","high"],documents=["a","target"],target=1,gold=0)
        with self.assertRaises(ValueError):
            c104.controls([e],[dict(text=" A ",levels=["other","high"])])

    def test_screen_requires_coverage_and_target_retention(self):
        m=dict(negative_acceptance=.08,coverage=.8,modal_correct=35,
               target_retained_accepted=36,positive_accepted=36)
        self.assertTrue(c104.qualifies(m,35))
        for field,value in (("negative_acceptance",.081),("coverage",.79),
                            ("modal_correct",34),("target_retained_accepted",35)):
            with self.subTest(field=field):
                self.assertFalse(c104.qualifies(dict(m,**{field:value}),35))

    def test_presence_gate_cannot_resolve_abstention(self):
        head=dict(weights=[0.]*16,bias=100.)
        rows=[dict(eligible=False,features=np.ones(16)),dict(eligible=True,features=np.ones(16))]
        self.assertIsNone(c104.probabilities(rows,head)[0])
        self.assertGreater(c104.probabilities(rows,head)[1],.99)

    def test_negative_acceptance_not_masked_by_positive_accuracy(self):
        rows=[dict(positive=True,retained=True,modal_correct=True,exact_correct=False)]*9
        rows += [dict(positive=False,retained=False,modal_correct=False,exact_correct=False)]
        m=c104.metrics(rows,[1.]*10,.5)
        self.assertEqual(m["negative_acceptance"],1.)
        self.assertEqual(m["selective_modal_accuracy"],1.)
        self.assertFalse(c104.qualifies(m,9))

    def test_distribution_shape_and_normalization(self):
        self.assertAlmostEqual(c104.entropy([.5,.5]),1.)
        self.assertAlmostEqual(c104.entropy([1.,0.]),0.)
        with self.assertRaises(ValueError):
            c104.entropy([.5,.6])


if __name__=="__main__":
    unittest.main()
