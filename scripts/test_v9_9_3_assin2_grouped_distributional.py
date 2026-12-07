import json
import unittest
from pathlib import Path

from v9_9_3_assin2_grouped_distributional import EXTRA, eligible, tokens, verify_report


class DistributionalEvidenceTests(unittest.TestCase):
    def setUp(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.raw=(audit/'assin2-grouped-distributional-v1.json').read_bytes()
        self.prior=(audit/'assin2-grouped-soft-alignment-v1.json').read_bytes()
        self.base=(audit/'assin2-relation-interactions-v1.json').read_bytes()

    def test_excludes_numeric_and_negation_markers_from_context_embedding(self):
        self.assertEqual(len(EXTRA),12)
        self.assertEqual(tokens('N\u00c3O pagou 120.'),['n\u00e3o','pagou','120'])
        for token in ('n\u00e3o','sem','nunca','123','a1'):
            self.assertFalse(eligible(token))
        self.assertTrue(eligible('pagou'))

    def test_committed_folds_reconcile_with_frozen_reference(self):
        result=verify_report(self.raw,self.prior,self.base)['overall']
        self.assertEqual((result['base']['correct'],result['distributional']['correct']),(4228,4188))
        self.assertEqual((result['rescued'],result['regressed']),(129,169))
        self.assertEqual(result['families'],819)

    def test_rejects_scope_identity_and_protocol_changes(self):
        for field,value in [('formal_qualification',True),('prior_sha256','0'*64),('fold_assignment_sha256','0'*64),('train_only',False)]:
            report=json.loads(self.raw);report[field]=value
            with self.subTest(field=field),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),self.prior,self.base)
        report=json.loads(self.raw);report['protocol']['dimension']=128
        with self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),self.prior,self.base)

    def test_rejects_observation_and_fit_inventory_drift(self):
        for change in ('base','fold','score','summary','fit'):
            report=json.loads(self.raw)
            if change=='base':report['observations'][0]['base']=.123456
            elif change=='fold':report['observations'][0]['fold']=(report['observations'][0]['fold']+1)%5
            elif change=='score':report['observations'][0]['distributional']=2.
            elif change=='summary':report['summary']['overall']['distributional']['correct']+=1
            else:report['fit_inventory']['0']['fit_rows']+=1
            with self.subTest(change=change),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),self.prior,self.base)


if __name__=='__main__':
    unittest.main()
