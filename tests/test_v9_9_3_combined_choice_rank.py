import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
import torch
from v9_9_3_train_choice_combined_rank import combined_rank,kit_rows,missing_intent_group,applicability_loss,positive_retention_loss
from v9_9_3_reconstruct_kit_choice import fingerprint


class CombinedChoiceRankTests(unittest.TestCase):
    def test_positive_retention_protects_absolute_gold_logits_only(self):
        app=torch.tensor([[2.,0.],[0.,3.],[0.,0.]],requires_grad=True)
        cross=torch.tensor([[3.,0.],[0.,-2.],[0.,0.]],requires_grad=True)
        old=torch.ones_like(app);gold=torch.tensor([0,1,-1]);intent=torch.tensor([True,True,False])
        loss=positive_retention_loss(app,cross,old,old,gold,intent);loss.backward()
        self.assertEqual(float(app.grad.abs().sum()),0.)
        self.assertGreater(float(cross.grad[0,0]),0.)
        self.assertLess(float(cross.grad[1,1]),0.)
        self.assertEqual(float(cross.grad[2].abs().sum()),0.)
        app2=torch.zeros_like(app,requires_grad=True);positive_retention_loss(app2,old,old,old,gold,intent).backward()
        self.assertLess(float(app2.grad[0,0]),0.)
        self.assertEqual(float(app2.grad[0,1]),0.)

    def test_missing_group_removes_gold_without_mutating_original(self):
        row=dict(id='q',source='intent',gold=1,candidates=['a','b','c'])
        out=missing_intent_group(row)
        self.assertEqual(out['candidates'],['a','c'])
        self.assertEqual(out['gold'],-1)
        self.assertEqual(row['candidates'],['a','b','c'])
        with self.assertRaises(ValueError):missing_intent_group(dict(row,source='kit'))
        with self.assertRaises(ValueError):missing_intent_group(dict(row,candidates=['a','b',' B.']))

    def test_applicability_supervision_ignores_padding_and_kit(self):
        app=torch.tensor([[0.,0.,99.],[0.,-1.,99.],[99.,99.,99.]],requires_grad=True)
        valid=torch.tensor([[True,True,False],[True,True,False],[True,True,True]])
        gold=torch.tensor([0,-1,1]);intent=torch.tensor([True,False,False]);missing=gold==-1
        loss=applicability_loss(app,valid,gold,intent,missing);loss.backward()
        self.assertLess(float(app.grad[0,0]),0)
        self.assertGreater(float(app.grad[0,1]),0)
        self.assertGreater(float(app.grad[1,0]),0)
        self.assertEqual(float(app.grad[0,2]),0.)
        self.assertTrue(torch.equal(app.grad[2],torch.zeros(3)))

    def test_padding_and_common_cross_offset_do_not_change_valid_rank(self):
        fast=torch.tensor([[.2,.3,0.]])
        ch=torch.tensor([[1.,2.,999.]])
        app=torch.zeros_like(ch);mask=torch.tensor([[True,True,False]])
        weights=[1.4,.12,.078,.45,.15]
        actual=combined_rank(fast,ch,app,mask,weights)
        expected=combined_rank(fast[:,:2],ch[:,:2],app[:,:2],mask[:,:2],weights)
        self.assertTrue(torch.allclose(actual[:,:2],expected))
        self.assertTrue(torch.allclose(actual,combined_rank(fast,ch+10,app,mask,weights)))
        self.assertEqual(int(actual.argmax(-1)),1)
        self.assertLess(float(actual[0,2]),-1000)

    def test_reconstructed_observation_is_not_replaced_with_instruction_or_gold(self):
        row=dict(id='r',family='f',gold='b',observation_id='obs',request={'evidence':[{'id':'obs','excerpt':'Current measured fact'},{'id':'policy','excerpt':'Rule'}],'questions':{'routing':{'criteria':{'b':'Option B','a':'Option A'}}}})
        corpus=dict(development_only=True,formal_qualification=False,train=[row],holdout=[],train_inventory_sha256=fingerprint([row]),holdout_inventory_sha256=fingerprint([]))
        actual=kit_rows(corpus)['train'][0]
        self.assertEqual(actual['query'],'Current measured fact')
        self.assertEqual(actual['candidates'],['Option A','Option B'])
        self.assertEqual(actual['gold'],1)
        corpus['train_inventory_sha256']='invalid'
        with self.assertRaisesRegex(ValueError,'lineage'):kit_rows(corpus)


if __name__=='__main__':unittest.main()
