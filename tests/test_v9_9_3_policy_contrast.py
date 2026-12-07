import copy
import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_build_policy_contrast import make_corpus, validate
from v9_9_3_train_policy_contrast import selection_metrics, balanced_pair_loss, pair_targets


class PolicyContrastTests(unittest.TestCase):
    def test_corpus_has_four_outcomes_and_disjoint_families(self):
        data=make_corpus(); groups=data['groups']
        self.assertEqual(sum(map(len,groups.values())),180)
        for rows in groups.values():
            self.assertEqual({r['status'] for r in rows},{'unique','absent','ambiguous','unknown'})
        self.assertEqual(len(set(r['family'] for rows in groups.values() for r in rows)),10)
        corrupted=copy.deepcopy(groups);corrupted['report'][0]['family']=groups['fit'][0]['family']
        with self.assertRaises(ValueError):validate(corrupted)

    def test_unknown_mask_and_ambiguous_pair_truth(self):
        rows=make_corpus()['groups']['fit']; labels=pair_targets(rows,3)
        for i,r in enumerate(rows):
            self.assertEqual(labels[i,:2].tolist(),r['pair_labels'])
            self.assertEqual(labels[i,2].item(),-1)
            if r['status']=='ambiguous':self.assertEqual(r['pair_labels'],[1,1])
        logits=torch.zeros(1,3,requires_grad=True);balanced_pair_loss(logits,torch.tensor([[1,0,-1]])).backward()
        self.assertLess(logits.grad[0,0],0);self.assertGreater(logits.grad[0,1],0);self.assertEqual(logits.grad[0,2],0)

    def test_selection_forbids_trading_individual_correct_cases(self):
        def state(a,w):return dict(accepted=torch.tensor(a),winner=torch.tensor(w))
        old=state([True,False,True],[0,0,0]); new=state([False,True,False],[0,0,0]); gold=torch.tensor([0,0,-1]); policy=torch.tensor([False,True,False])
        m=selection_metrics(old,new,gold,policy)
        self.assertEqual(m['retained_losses'],1);self.assertFalse(m['eligible'])
        self.assertTrue(selection_metrics(old,state([True,True,False],[0,0,0]),gold,policy)['eligible'])

    def test_selection_forbids_new_unsafe_accept_even_if_net_improved(self):
        old=dict(accepted=torch.tensor([True,True,False]),winner=torch.tensor([0,0,0]))
        new=dict(accepted=torch.tensor([False,False,True]),winner=torch.tensor([0,0,0]))
        m=selection_metrics(old,new,torch.tensor([-1,-1,-1]),torch.tensor([True,True,True]))
        self.assertEqual(m['bad_accepts_recovered'],2);self.assertEqual(m['new_bad_accepts'],1);self.assertFalse(m['eligible'])


if __name__=='__main__':unittest.main()
