import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
import torch
from v9_9_3_train_ordinal_specialist import OrdinalHead,checked_features,probabilities,metrics,FEATURE_COUNT


class OrdinalSpecialistTests(unittest.TestCase):
    def test_zero_residual_replays_legacy_logits_and_level_permutation(self):
        x=checked_features([[.1]*FEATURE_COUNT,[.3]*FEATURE_COUNT,[.2]*FEATURE_COUNT],3)
        w=torch.arange(7,dtype=torch.float32);head=OrdinalHead(FEATURE_COUNT)
        mean=torch.zeros(FEATURE_COUNT);scale=torch.ones(FEATURE_COUNT)
        baseline=probabilities(x,None,None,None,w,1.)
        actual=probabilities(x,head,mean,scale,w,1.)
        self.assertTrue(torch.equal(baseline,actual))
        order=torch.tensor([2,0,1]);self.assertTrue(torch.allclose(probabilities(x[order],head,mean,scale,w,1.),actual[order]))

    def test_rejects_bad_features_and_does_not_credit_modal_ties(self):
        with self.assertRaisesRegex(ValueError,'Invalid'):checked_features([[0.]*44,[0.]*44],2)
        with self.assertRaisesRegex(ValueError,'Invalid'):checked_features([[float('nan')]*45,[0.]*45],2)
        self.assertIsNone(metrics(torch.tensor([.5,.5]),1)['modal'])


if __name__=='__main__':unittest.main()
