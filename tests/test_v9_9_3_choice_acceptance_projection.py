import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_train_choice_acceptance_projection import gate_replay, objective, verify_replay


def policy():
    return {'choice_gate': {'rank_weights':[1.,0.,0.,0.,0.], 'rerank_top_k':2,
                            'score_temp':.5, 'min_cos_floor':.2},
            'v96': {'accept_weights_v96':[0.]*6+[1.]+[0.]*5,
                    'accept_bias_v96':0., 'platt_a_v96':1., 'platt_b_v96':0.,
                    'min_pair_app_floor':.5, 'min_cos_centered_floor':.2,
                    'accept_threshold_v96':.5}}


class AcceptanceProjectionTests(unittest.TestCase):
    def setUp(self):
        self.cos = torch.tensor([[.8,.5,.3,9.],[.8,.5,.3,9.]], dtype=torch.float64)
        self.pairs = torch.zeros((2,4,9), dtype=torch.float64)
        self.pairs[:,:,0] = .4; self.pairs[:,:,1] = .6
        self.valid = torch.tensor([[True,True,True,False]]*2)
        self.duplicate = torch.zeros((2,4,4), dtype=torch.bool)
        self.spec = policy()

    def infer(self, cos):
        return gate_replay(cos,self.pairs,self.valid,self.duplicate,self.spec)

    def test_all_features_and_probability(self):
        result = self.infer(self.cos)
        expected_p = (torch.softmax(torch.tensor([.8,.5,.3],dtype=torch.float64)/.5,0)[0]*3).log()/5.5
        expected = torch.tensor([.4,.6,0.,0.,.5,.5,float(expected_p),0.,0.,0.,0.,0.],dtype=torch.float64)
        torch.testing.assert_close(result['features'][0,0], expected)
        self.assertTrue(result['accepted'].all())
        self.assertEqual(result['selected'][0].tolist(),[True,True,False,False])

    def test_structural_guard_and_duplicate_cannot_be_bypassed(self):
        self.pairs[0,0,8] = 1.
        self.duplicate[1,0,1] = True
        result = self.infer(self.cos)
        self.assertEqual(result['winner'].tolist(),[1,0])
        self.assertEqual(result['accepted'].tolist(),[True,False])

    def test_objective_differentiates_and_rejects_absent_confidence(self):
        old = self.infer(self.cos)
        changed = self.cos.clone().requires_grad_()
        result = self.infer(changed)
        loss = objective(result,old,torch.tensor([0,-1]),self.spec)
        loss.backward()
        self.assertTrue(torch.isfinite(changed.grad).all())
        self.assertGreater(changed.grad[1,0].item(),0.)

    def test_replay_fails_closed_on_wrong_capture(self):
        result = self.infer(self.cos)
        rows = [{'features':result['features'][i,0].tolist(), 'p_accept':float(result['logits'][i,0].sigmoid()),
                 'winner':'00000000','accepted':True} for i in range(2)]
        self.assertEqual(verify_replay(result,{'rows':rows})['winner_mismatches'],0)
        rows[0]['accepted'] = False
        with self.assertRaises(ValueError): verify_replay(result,{'rows':rows})


if __name__ == '__main__': unittest.main()
