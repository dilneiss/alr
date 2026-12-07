import json
import unittest
from pathlib import Path

from v9_9_3_assin2_relation_interactions import FEATURES, relational, paired, verify_report


class RelationInteractionsTests(unittest.TestCase):
    def setUp(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.raw=(audit/'assin2-relation-interactions-v1.json').read_bytes()
        self.base=(audit/'assin2-fresh-baselines-v1.json').read_bytes()
        self.fusion=(audit/'assin2-selective-fusion-v1.json').read_bytes()

    def test_directional_multiset_and_order(self):
        row=dict(premise='a b a c',hypothesis='a b')
        a=relational(row);b=relational(dict(premise=row['hypothesis'],hypothesis=row['premise']))
        self.assertEqual(len(a),30)
        self.assertEqual(len(FEATURES),50)
        self.assertEqual(a[17:19],[.5,1.])
        self.assertEqual(b[17:19],[1.,.5])
        self.assertEqual(a[25:27],[1.,0.])
        self.assertEqual(relational(dict(premise='!',hypothesis='?'))[17:20],[0.,0.,0.])
        with self.assertRaises(ValueError):relational(dict(premise='',hypothesis=''))

    def test_paired_accounting(self):
        self.assertEqual(paired([0,1,1],[None,1,0],[0,None,1]),dict(rescued=2,regressed=1,changed=3))

    def test_committed_candidate_reconciles_and_is_rejected(self):
        result=verify_report(self.raw,self.base,self.fusion)
        self.assertEqual(result['baseline']['correct_accepted'],304)
        self.assertEqual(result['candidate']['correct_accepted'],345)
        self.assertEqual(result['candidate']['false_affirm'],10)
        self.assertEqual(result['paired']['rescued']-result['paired']['regressed'],41)
        self.assertFalse(result['diagnostic_improvement'])

    def test_rejects_tampering(self):
        for change in ('policy','metric','promotion','protocol'):
            r=json.loads(self.raw)
            if change=='policy':r['candidate_policy']['positive']=.99
            elif change=='metric':r['roles']['validation']['candidate']['correct_accepted']+=1
            elif change=='promotion':r['promotion_eligible']=True
            else:r['protocol']['parameters']['max_iter']=181
            with self.subTest(change=change),self.assertRaises(ValueError):verify_report(json.dumps(r).encode(),self.base,self.fusion)


if __name__=='__main__':
    unittest.main()
