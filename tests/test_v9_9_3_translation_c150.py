import sys
import unittest
from pathlib import Path
import numpy as np
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_translation_c150 import Translation, best, standardized

class TranslationTests(unittest.TestCase):
    def test_learns_nonoverlapping_synonyms(self):
        model=Translation().fit([("refund","money back"),("login","enter account")]*4)
        self.assertGreater(model.score("money back","refund"),model.score("money back","login"))
        self.assertGreater(model.score("enter account","login"),model.score("enter account","refund"))

    def test_normalized_channels(self):
        model=Translation().fit([("refund request","money back"),("login request","enter account")])
        self.assertAlmostEqual(sum(model.background.values()),1.)
        for row in model.table.values():
            self.assertAlmostEqual(sum(row.values()),1.)

    def test_unknown_is_neutral(self):
        model=Translation().fit([("refund","money back"),("login","enter account")])
        self.assertAlmostEqual(model.score("money","unseen"),0.)
        self.assertEqual(model.score("unseen","refund"),0.)

    def test_ties_and_degenerate_blend(self):
        self.assertIsNone(best([1.,1.]))
        np.testing.assert_array_equal(standardized([1.,1.]),[0.,0.])
        self.assertEqual(best([0.,2.]),1)

if __name__=="__main__":
    unittest.main()
