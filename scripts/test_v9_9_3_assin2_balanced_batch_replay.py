import json
import unittest
from pathlib import Path

from v9_9_3_assin2_balanced_batch_replay import verify_report


class BalancedBatchReplayTests(unittest.TestCase):
    def setUp(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.raw=(audit/'assin2-balanced-batch-v1.json').read_bytes()
        self.inputs=[(audit/n).read_bytes() for n in ('assin2-batch-replay-v1.json','assin2-parallel-batch-replay-v1.json','assin2-pool-arena-v1.json','assin2-shared-batch-v1.json','assin2-prepared-batch-v1.json')]

    def test_committed_balanced_matrix(self):
        result=verify_report(self.raw,*self.inputs)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)
        self.assertFalse(result['formal_qualification'])

    def test_rejects_mode_identity_and_promotion_drift(self):
        for field,value in [('mode','persistent-pool'),('assignment','round-robin'),('prepared_report_sha256','0'*64),('binary_sha256',json.loads(self.inputs[-1])['binary_sha256']),('formal_qualification',True)]:
            record=json.loads(self.raw);record[field]=value
            with self.subTest(field=field),self.assertRaises(ValueError):verify_report(json.dumps(record).encode(),*self.inputs)

    def test_rejects_changed_predictions_and_predecessor(self):
        report=json.loads(self.raw);report['variants']['int8']['roles']['validation']['compact']['runs']['64']['4']['max_probability_error']=.01
        with self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),*self.inputs)
        shared=json.loads(self.inputs[-2]);shared['promotion_eligible']=True
        with self.assertRaises(ValueError):verify_report(self.raw,*self.inputs[:-2],json.dumps(shared).encode(),self.inputs[-1])


if __name__=='__main__':
    unittest.main()
