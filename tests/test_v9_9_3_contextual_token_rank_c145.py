import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_contextual_token_rank_c145 import pair_features, contrasts, rank_rows, FEATURES


class ContextualTokenRankTests(unittest.TestCase):
    def test_alignment_distinguishes_local_matches(self):
        q = (np.eye(2), np.array([1.,0.]))
        c = [(np.eye(2), np.array([1.,0.])), (np.array([[1.,0.]]), np.array([1.,0.]))]
        f = pair_features(q,c)
        self.assertEqual(f[0,0],f[1,0])
        self.assertGreater(f[0,1],f[1,1])

    def test_hard_negatives_exclude_gold(self):
        f=np.zeros((1,7,len(FEATURES)))
        f[0,:,0]=np.arange(7)
        rows=contrasts(f,np.array([6]))
        self.assertEqual(rows.shape,(5,len(FEATURES)))
        np.testing.assert_array_equal(rows[:,0],[1,2,3,4,5])

    def test_rank_ties_unresolved(self):
        f=np.zeros((1,2,len(FEATURES)))
        self.assertIsNone(rank_rows(f,[0],np.ones(len(FEATURES)))[0]['direct'])
        self.assertIsNone(rank_rows(f,[0],np.ones(len(FEATURES)))[0]['contextual_ranker'])


if __name__ == '__main__':
    unittest.main()
