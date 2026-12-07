import json
import unittest
from pathlib import Path

from v9_9_3_assin2_pool_replay import verify_report


class PoolEvidenceTests(unittest.TestCase):
    def setUp(self):
        audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.raw = (audit/'assin2-pool-replay-v1.json').read_bytes()
        self.prior = (audit/'assin2-batch-replay-v1.json').read_bytes()
        self.parallel = (audit/'assin2-parallel-batch-replay-v1.json').read_bytes()

    def test_complete_pool_evidence(self):
        result = verify_report(self.raw,self.prior,self.parallel)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)

    def test_rejects_wrong_mode_digest_and_reused_binary(self):
        for field,value in [('mode','scoped'),('parallel_report_sha256','0'*64),
                            ('binary_sha256',json.loads(self.parallel)['binary_sha256'])]:
            report = json.loads(self.raw)
            report[field] = value
            with self.subTest(field=field),self.assertRaises(ValueError):
                verify_report(json.dumps(report).encode(),self.prior,self.parallel)

    def test_rejects_incomplete_matrix_and_promotion(self):
        report = json.loads(self.raw)
        del report['variants']['int8']['roles']['validation']['compact']['runs']['64']['4']
        with self.assertRaises(ValueError): verify_report(json.dumps(report).encode(),self.prior,self.parallel)
        report = json.loads(self.raw)
        report['promotion_eligible'] = True
        with self.assertRaises(ValueError): verify_report(json.dumps(report).encode(),self.prior,self.parallel)


if __name__ == '__main__':
    unittest.main()
