import json
import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_shared_batch_replay import verify_report


class SharedBatchEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.inputs = [(self.audit/name).read_bytes() for name in ('assin2-batch-replay-v1.json', 'assin2-parallel-batch-replay-v1.json', 'assin2-pool-arena-v1.json')]
        self.fixture = json.loads(self.inputs[2])
        self.fixture.update(mode='shared-batch-features', binary_sha256='f'*64, script_sha256='e'*64,
                            arena_report_sha256=sha(self.inputs[2]),cache_payload_limit_bytes=1048576,cache_text_limit_bytes=2048)

    def verify(self, report):
        return verify_report(json.dumps(report).encode(),*self.inputs)

    def test_complete_matrix(self):
        result=self.verify(self.fixture)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)
        self.assertFalse(result['formal_qualification'])

    def test_committed_shared_report(self):
        result=verify_report((self.audit/'assin2-shared-batch-v1.json').read_bytes(),*self.inputs)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)
        self.assertFalse(result['formal_qualification'])

    def test_rejects_identity_and_budget_drift(self):
        for field,value in [('mode','persistent-pool'),('arena_report_sha256','0'*64),('binary_sha256',json.loads(self.inputs[2])['binary_sha256']),
                            ('cache_payload_limit_bytes',1048577),('cache_payload_limit_bytes',1048576.0),('cache_text_limit_bytes',2049),('promotion_eligible',True)]:
            with self.subTest(field=field),self.assertRaises(ValueError): self.verify(dict(self.fixture,**{field:value}))

    def test_rejects_changed_probability_and_missing_workers(self):
        for change in ('probability','worker'):
            report=json.loads(json.dumps(self.fixture))
            runs=report['variants']['int8']['roles']['validation']['compact']['runs']['64']
            if change=='probability': runs['4']['max_probability_error']=0.01
            else: del runs['4']
            with self.subTest(change=change),self.assertRaises(ValueError): self.verify(report)


if __name__=='__main__':
    unittest.main()
