import sys
import unittest
from pathlib import Path
import numpy as np
from scipy import sparse
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_asymmetric_ridge_c159 import solve_ridge,transferred,predict

class AsymmetricRidgeTests(unittest.TestCase):
    def test_asymmetric_mapping(self):
        q=sparse.csr_matrix([[1.,0.],[0.,1.]])
        d=sparse.csr_matrix([[0.,1.],[1.,0.]])
        np.testing.assert_allclose(transferred(q,q,q,d,solve_ridge(q)),[[0,1],[1,0]])
    def test_zero_query_neutral(self):
        q=sparse.eye(2,format="csr")
        np.testing.assert_array_equal(transferred(sparse.csr_matrix((1,2)),q,q,q,solve_ridge(q)),[[0,0]])
    def test_singular_anchors_regularized(self):
        q=sparse.csr_matrix([[1.,0.],[1.,0.]])
        self.assertTrue(np.isfinite(solve_ridge(q)).all())
    def test_hybrid_constant_channel_neutral(self):
        self.assertEqual(predict([.1,.2],[0.,0.])["hybrid"],1)

if __name__=="__main__":unittest.main()
