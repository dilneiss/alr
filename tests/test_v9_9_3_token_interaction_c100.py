"""C100 token ranker regression tests."""
import sys
import unittest
from pathlib import Path
import numpy as np

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
import v9_9_3_token_interaction_c100 as c100


def sample():
    rows=[dict(gold=0,domain="banking77",surface="primary"),
          dict(gold=1,domain="clinc150",surface="primary")]
    observed=[dict(features=[[1.]*12,[0.]*12],runtime_scores=[.1,.2],runtime_rank=[1,0]),
              dict(features=[[0.]*12,[1.]*12],runtime_scores=[.2,.1],runtime_rank=[0,1])]
    return rows,observed


class TokenInteractionTests(unittest.TestCase):
    def test_constant_scores_do_not_produce_nan(self):
        self.assertEqual(c100.standardize([2.,2.]).tolist(),[0.,0.])

    def test_pairwise_fit_uses_hard_negatives(self):
        rows,observed=sample()
        policy,n=c100.fit(rows,observed,1.)
        self.assertEqual(n,2)
        self.assertEqual([c100.rank(o,policy) for o in observed],[0,1])

    def test_rank_rejects_nonfinite_features(self):
        _,observed=sample()
        observed[0]["features"][0][0]=float("nan")
        with self.assertRaisesRegex(ValueError,"invalid feature array"):
            c100.rank(observed[0],None)

    def test_calibration_requires_no_view_regression(self):
        rows,observed=sample()
        # Reverse the gold of one held-out domain: improvement in the other
        # domain must not conceal a regression in this one.
        held=[dict(rows[0]),dict(rows[1],gold=1)]
        selection=c100.choose(rows,observed,held,[observed[0],observed[0]])
        self.assertFalse(selection["passed"])
        self.assertEqual(len(selection["screened"]),12)

    def test_baseline_respects_runtime_order_not_raw_logits(self):
        _,observed=sample()
        observed[0]["runtime_scores"]=[5.,0.]
        self.assertEqual(c100.rank(observed[0],None),1)


if __name__=="__main__":
    unittest.main()
