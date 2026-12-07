import json
import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_pool_arena_replay import verify_report


class ArenaEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.inputs = [(self.audit/name).read_bytes() for name in ('assin2-pool-replay-v1.json','assin2-batch-replay-v1.json','assin2-parallel-batch-replay-v1.json')]
        self.predecessor = json.loads(self.inputs[0])

    def fixture(self):
        report = json.loads(self.inputs[0])
        report.update(binary_sha256='f'*64,script_sha256='e'*64,input_representation='reusable-utf8-arena',
                      max_retained_input_text_bytes_per_worker=65536,arena_predecessor_sha256=sha(self.inputs[0]),
                      replay_script_sha256=self.predecessor['script_sha256'])
        return report

    def test_reconciles_complete_predecessor_matrix(self):
        result = verify_report(json.dumps(self.fixture()).encode(),*self.inputs)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)

    def test_committed_arena_report_reconciles(self):
        result=verify_report((self.audit/'assin2-pool-arena-v1.json').read_bytes(),*self.inputs)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)
        self.assertFalse(result['formal_qualification'])

    def test_rejects_wrong_predecessor_binary_and_retention(self):
        for field,value in [('arena_predecessor_sha256','0'*64),('binary_sha256',self.predecessor['binary_sha256']),
                            ('max_retained_input_text_bytes_per_worker',65537),('input_representation','strings'),
                            ('replay_script_sha256','0'*64),('promotion_eligible',True)]:
            report=self.fixture();report[field]=value
            with self.subTest(field=field),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),*self.inputs)

    def test_rejects_changed_probability(self):
        report=self.fixture()
        report['variants']['int8']['roles']['validation']['compact']['runs']['64']['4']['max_probability_error']=0.01
        with self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),*self.inputs)


if __name__=='__main__':
    unittest.main()
