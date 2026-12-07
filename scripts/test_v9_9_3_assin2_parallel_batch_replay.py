import json
import unittest
from pathlib import Path

from v9_9_3_assin2_parallel_batch_replay import verify_report


class ParallelBatchEvidenceTests(unittest.TestCase):
    def setUp(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.raw=(audit/'assin2-parallel-batch-replay-v1.json').read_bytes()
        self.prior=(audit/'assin2-batch-replay-v1.json').read_bytes()

    def test_committed_matrix_reconciles(self):
        result=verify_report(self.raw,self.prior)
        self.assertEqual(result['decision_comparisons'],81810)
        self.assertEqual(result['probability_comparisons'],163620)
        self.assertEqual(result['rejected_controls'],78)

    def test_rejects_missing_worker_and_changed_predictions(self):
        for mutation in ('missing','changed','promotion','controls'):
            report=json.loads(self.raw)
            runs=report['variants']['int8']['roles']['validation']['compact']['runs']['64']
            if mutation=='missing': del runs['4']
            elif mutation=='changed': runs['4']['changed_decisions']=1
            elif mutation=='promotion': report['promotion_eligible']=True
            else: report['variants']['int8']['rejected_controls']['compact'].pop()
            with self.subTest(mutation=mutation),self.assertRaises(ValueError):
                verify_report(json.dumps(report).encode(),self.prior)


if __name__=='__main__':
    unittest.main()
