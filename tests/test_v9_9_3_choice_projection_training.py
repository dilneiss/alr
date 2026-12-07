import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_train_choice_projection import bounded_rank, replay_loss, make_groups
from v9_9_3_train_intent_projection import POOLS
from v9_9_3_reconstruct_kit_choice import fingerprint


class ChoiceProjectionTrainingTests(unittest.TestCase):
    def test_dynamic_shortlist_and_full_pool_probability(self):
        cos = torch.tensor([[.8, .7, .6, 9.]])
        offset = torch.zeros_like(cos)
        cross = torch.tensor([[0., 0., 99., 99.]])
        app = torch.zeros_like(cos)
        valid = torch.tensor([[True, True, True, False]])
        w = [1., 0., 0., .2, 0.]
        fast, rank, selected, winner, feature = bounded_rank(cos, offset, cross, app, valid, w, 2, .5)
        self.assertEqual(selected.tolist(), [[True, True, False, False]])
        self.assertEqual(winner.item(), 0)
        expected = (torch.softmax(torch.tensor([.9, .8, .6])/.5, 0)[0]*3).log()/5.5
        torch.testing.assert_close(feature[0], expected)
        changed = cos.clone(); changed[0, 2] = .95
        result = bounded_rank(changed, offset, cross, app, valid, w, 2, .5)
        self.assertEqual(result[2].tolist(), [[True, False, True, False]])
        self.assertEqual(result[3].item(), 2)

    def test_padding_and_stable_ties(self):
        cos = torch.tensor([[.3, .3, .1, 99.]])
        zeros = torch.zeros_like(cos); valid = torch.tensor([[True, True, False, False]])
        result = bounded_rank(cos, zeros, zeros, zeros, valid, [1.,0.,0.,.2,.1], 14, .3)
        self.assertEqual(result[2].tolist(), valid.tolist())
        self.assertEqual(result[3].item(), 0)
        self.assertAlmostEqual(result[4].item(), 0.)

    def test_missing_pool_replay_has_finite_gradient(self):
        old = torch.tensor([[.8, .3, .2], [.3, .2, .1]])
        new = torch.tensor([[.5, .4, .2], [.9, .2, .1]], requires_grad=True)
        zeros = torch.zeros_like(old); valid = torch.ones_like(old, dtype=torch.bool)
        def infer(v):
            return bounded_rank(v, zeros, zeros, zeros, valid, [1.,0.,0.,.2,.1], 2, .2)
        loss = replay_loss(infer(new), infer(old), torch.tensor([0,-1]))
        loss.backward()
        self.assertTrue(torch.isfinite(new.grad).all())
        self.assertGreater(new.grad[1,0].item(), 0.)
        self.assertLess(new.grad[0,0].item(), 0.)

    def test_groups_exclude_held_text_and_keep_kit_negatives_unsynthesized(self):
        bundle = {'choice_pools': {p: {'candidates': [dict(label=f'l{i}',primary=f'{p} primary {i}',paraphrase=f'{p} alternate {i}') for i in range(20)], 'queries': [dict(label=f'l{i}',text=f'{p} query {i}') for i in range(20)]} for p in POOLS}}
        def row(name):
            return dict(id=name, family=name, request=dict(evidence=[dict(id='obs',excerpt=name+' observation')], questions={'routing':{'criteria':{'a':name+' A','b':name+' B'}}}), gold='a', observation_id='obs')
        kit = dict(development_only=True, formal_qualification=False, train=[row('train')], holdout=[row('held')])
        for split in ('train','holdout'):
            kit[split+'_inventory_sha256'] = fingerprint(kit[split])
        result = make_groups(bundle, kit, 10)
        for rows in result.values():
            self.assertEqual(sum(r['source']=='kit' for r in rows), 1)
            self.assertEqual(sum(r['source']=='intent' for r in rows), sum(r['source']=='missing' for r in rows))
            self.assertTrue(all(r['gold']==-1 for r in rows if r['source']=='missing'))
        tr = {r['query'] for r in result['train']}; held = {r['query'] for r in result['holdout']}
        self.assertFalse(tr & held)


if __name__ == '__main__':
    unittest.main()
