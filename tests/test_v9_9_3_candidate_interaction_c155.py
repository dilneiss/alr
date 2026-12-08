import sys
import unittest
from pathlib import Path
import numpy as np
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_candidate_interaction_c155 import features,contrasts,score,verdict

class CandidateInteractionTests(unittest.TestCase):
    def test_coordinate_interaction_distinguishes_equal_cosine(self):
        q=np.array([1.,1.]);c=np.array([[1.,0.],[0.,1.]])
        f=features(q,c)
        self.assertEqual(f[0,0],f[1,0])
        self.assertFalse(np.array_equal(f[0],f[1]))
    def test_gold_excluded_from_negatives(self):
        q=np.array([[1.,0.]]);c=np.array([[i,0.] for i in range(7)])
        x=contrasts(q,c,[6])
        np.testing.assert_array_equal(x[:,0],[1,2,3,4,5])
    def test_invalid_scale_rejected(self):
        with self.assertRaises(ValueError):score(np.ones(2),np.eye(2),np.ones(5),np.zeros(5))
    def test_all_views_required_and_regression_veto(self):
        m={str(i):dict(total=100,direct=70,candidate=75) for i in range(8)}
        self.assertTrue(verdict(m)["diagnostic_pass"])
        m["0"]["candidate"]=69
        self.assertFalse(verdict(m)["diagnostic_pass"])
        del m["0"]
        with self.assertRaises(ValueError):verdict(m)

if __name__=="__main__":unittest.main()
