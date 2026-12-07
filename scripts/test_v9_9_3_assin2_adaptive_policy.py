import json
import unittest
from pathlib import Path

from v9_9_3_assin2_adaptive_batch_replay import verify_report as verify_parity
from v9_9_3_assin2_adaptive_policy_profile import NAMES, SAMPLE, inventory, order, selected, verify_report


class AdaptivePolicyTests(unittest.TestCase):
    def setUp(self):
        self.audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'

    def read(self,n):return (self.audit/n).read_bytes()

    def parity(self,raw):
        return verify_parity(raw,*[self.read(n) for n in ('assin2-batch-replay-v1.json','assin2-parallel-batch-replay-v1.json','assin2-pool-arena-v1.json','assin2-shared-batch-v1.json','assin2-prepared-batch-v1.json','assin2-balanced-batch-v1.json')])

    def profile(self,raw):return verify_report(raw,*[self.read(n) for n in NAMES])

    def test_policy_boundaries_and_indivisible_row(self):
        self.assertFalse(selected([5]*32,4))
        costs=[6]+[7]*7+[5]*24
        self.assertTrue(selected(costs,4))
        costs[1]=6
        self.assertFalse(selected(costs,4))
        self.assertFalse(selected([600]+[5]*63,4))
        self.assertFalse(selected([100]*8+[1]*23,4))
        self.assertFalse(selected([100]*16+[1]*48,16))

    def test_order_and_sample_preserve_membership(self):
        self.assertEqual(len(set(SAMPLE)),550)
        self.assertEqual(SAMPLE[0],0);self.assertLess(SAMPLE[-1],5370)
        costs=[100]*16+[1]*16
        for workload in ('natural','clustered','interleaved'):
            self.assertEqual(sorted(order(costs,32,workload)),list(range(32)))
        self.assertTrue(inventory(costs,(32,4),'clustered')[0]['adaptive_balanced'])
        self.assertFalse(inventory(costs,(32,4),'interleaved')[0]['adaptive_balanced'])

    def test_committed_parity(self):
        raw=self.read(NAMES[2]);r=self.parity(raw)
        self.assertEqual(r['decision_comparisons'],81810);self.assertEqual(r['probability_comparisons'],163620);self.assertEqual(r['rejected_controls'],78)
        report=json.loads(raw);report['policy']='unconditional'
        with self.assertRaises(ValueError):self.parity(json.dumps(report).encode())

    def test_committed_branch_conformance_and_tampering(self):
        raw=self.read('assin2-adaptive-policy-debug-v1.json');r=self.profile(raw)
        self.assertEqual(r['profiles'],24);self.assertEqual(r['exact_predictions'],132000);self.assertGreater(r['balanced_batches'],0)
        self.assertFalse(r['formal_qualification'])
        for change in ('branch','cost','summary','partition','promotion'):
            report=json.loads(raw);run=report['variants']['int8']['workloads']['clustered']['64-4']
            if change=='branch':run['record']['samples'][0]['adaptive_balanced']=not run['record']['samples'][0]['adaptive_balanced']
            elif change=='cost':report['row_costs'][0]=0
            elif change=='summary':run['summary']['balanced_batches']+=1
            elif change=='partition':report['partition_sha256']='0'*64
            else:report['promotion_eligible']=True
            with self.subTest(change=change),self.assertRaises(ValueError):self.profile(json.dumps(report).encode())


if __name__=='__main__':
    unittest.main()
