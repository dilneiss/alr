import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_train_group_relations import eligible,groups,inventory,objective,paired_metrics
from v9_9_3_train_joint_relations import AUX,targets


class GroupRelationTests(unittest.TestCase):
    def test_disjoint_families_and_explicit_entity_negatives(self):
        parts=inventory()
        self.assertEqual({k:len(v) for k,v in parts.items()},{'fit':144,'selection':96,'holdout':96})
        for rows in parts.values():
            negatives=[r for r in rows if r['kind']=='other_entity']
            self.assertTrue(negatives)
            self.assertTrue(all(r['aux']['same_entity']==0 and r['aux']['same_predicate']==1 and r['relation']=='neutral' for r in negatives))
            self.assertEqual(len(groups(rows)),len({r['family'] for r in rows})*2)

    def test_group_loss_penalizes_weakest_member(self):
        y=torch.tensor([0,2]);b=torch.tensor([[.8,.1,.1],[.1,.1,.8]]);a=torch.full((2,len(AUX)),-1.);aux=torch.zeros_like(a);pairs=torch.tensor([[0,1]])
        good=torch.tensor([[5.,0.,0.],[0.,0.,5.]])
        weak=torch.tensor([[20.,0.,0.],[5.,0.,0.]])
        self.assertGreater(objective(weak,aux,b,y,a,pairs,2.,4.).item(),objective(good,aux,b,y,a,pairs,2.,4.).item())

    def test_selection_cannot_trade_regressions_for_gains(self):
        good=dict(regressed=0,new_neutral_decisive=0,lost_groups=0,gained_groups=1,recovered=1)
        self.assertTrue(eligible(good))
        for k in ('regressed','new_neutral_decisive','lost_groups'):
            self.assertFalse(eligible({**good,k:1,'recovered':100}))
        self.assertFalse(eligible({**good,'gained_groups':0}))

    def test_incomplete_group_fails(self):
        rows=inventory()['fit'];group=next(r['conflict_group'] for r in rows if r['conflict_group'])
        removed=False;subset=[]
        for r in rows:
            if not removed and r['conflict_group']==group:removed=True;continue
            subset.append(r)
        with self.assertRaises(ValueError):groups(subset)

    def test_paired_group_gain_is_not_aggregate_substitution(self):
        rows=inventory()['selection'];y,_=targets(rows);base=torch.nn.functional.one_hot(y,3).float();pred=base.clone();p=groups(rows)
        base[p[0,0]]=torch.roll(base[p[0,0]],1);pred[p[1,0]]=torch.roll(pred[p[1,0]],1)
        m=paired_metrics(rows,base,pred)
        self.assertEqual(m['gained_groups'],1);self.assertEqual(m['lost_groups'],1);self.assertFalse(eligible(m))


if __name__=='__main__':unittest.main()
