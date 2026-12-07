import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_train_choice_applicability import ResidualHead, modified_pairs, pair_objective


class ChoiceApplicabilityTests(unittest.TestCase):
    def test_zero_initial_residual(self):
        head=ResidualHead()
        self.assertTrue(torch.equal(head(torch.randn(3,4,41)),torch.zeros(3,4)))
        self.assertEqual(len(head.export()['hidden_weights']),32)

    def test_only_pair_app_changes(self):
        pairs=torch.randn(3,4,9,dtype=torch.float64)
        changed=modified_pairs(pairs,torch.ones(3,4))
        torch.testing.assert_close(changed[:,:,5],pairs[:,:,5]+1)
        torch.testing.assert_close(changed[:,:,:5],pairs[:,:,:5])
        torch.testing.assert_close(changed[:,:,6:],pairs[:,:,6:])

    def test_positive_and_negative_gradients(self):
        logits=torch.zeros(3,3,dtype=torch.float64,requires_grad=True)
        valid=torch.tensor([[True,True,False]]*3)
        intent=torch.tensor([True,False,False]); kit=torch.tensor([False,True,False]); missing=torch.tensor([False,False,True])
        loss=pair_objective(logits,logits.detach(),valid,torch.tensor([0,0,-1]),intent,kit,missing,.3)
        loss.backward()
        self.assertLess(logits.grad[0,0],0)
        self.assertGreater(logits.grad[0,1],0)
        self.assertLess(logits.grad[1,0],0)
        self.assertGreater(logits.grad[2,:2].sum(),0)
        self.assertTrue(torch.equal(logits.grad[:,2],torch.zeros(3,dtype=torch.float64)))


if __name__=='__main__':unittest.main()
