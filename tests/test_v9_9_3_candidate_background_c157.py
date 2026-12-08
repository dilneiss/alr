import sys
import unittest
from pathlib import Path
import numpy as np
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_candidate_background_c157 import background,verify,summarize,FLOOR

class CandidateBackgroundTests(unittest.TestCase):
    def test_background_is_candidate_specific(self):
        m,d=background(np.array([[1.,0.],[1.,0.]]),np.eye(2))
        np.testing.assert_array_equal(m,[1.,0.])
        np.testing.assert_array_equal(d,[FLOOR,FLOOR])
    def test_correction_cannot_escape_shortlist(self):
        winner,shortlist,status=verify([.9,.8,.7,.6],[.85,.1,.6,-100.],[.1]*4)
        self.assertEqual(winner,1)
        self.assertEqual(shortlist,[0,1,2])
        self.assertEqual(status,"verified")
    def test_boundary_tie_keeps_direct(self):
        self.assertEqual(verify([.9,.8,.7,.7],[0.]*4,[1.]*4),(0,None,"boundary_tie"))
    def test_invalid_scores_rejected(self):
        with self.assertRaises(ValueError):verify([1,2,3,4],[0]*4,[0]*4)
    def test_tied_verification_unresolved(self):
        self.assertIsNone(verify([4,3,2,1],[4,3,2,1],[1]*4)[0])

if __name__=="__main__":unittest.main()
