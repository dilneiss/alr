import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_batch_reuse_inventory import inventory
from v9_9_3_verify_paired_benchmark import strict_json


class BatchReuseTests(unittest.TestCase):
    def test_counts_cross_role_and_cross_worker_reuse(self):
        result=inventory([('a','b'),('b','c'),('a','c'),('x','x')])
        self.assertEqual(result['text_occurrences'],8)
        self.assertEqual(result['unique_raw_texts'],4)
        self.assertEqual(result['unique_pairs'],4)
        self.assertEqual(result['batch_sizes']['64']['batch_shared_repeat_occurrences'],4)
        workers=result['batch_sizes']['64']['workers']['4']
        self.assertEqual(workers['worker_local_repeat_occurrences'],1)
        self.assertEqual(workers['cross_worker_additional_repeat_occurrences'],3)

    def test_never_combines_separate_batches(self):
        result=inventory([('a','b')]*65)
        self.assertEqual(result['unique_pairs'],1)
        self.assertEqual(result['full_partition_repeat_occurrences'],128)
        self.assertEqual(result['batch_sizes']['64']['batch_shared_repeat_occurrences'],126)
        self.assertEqual(result['batch_sizes']['256']['batch_shared_repeat_occurrences'],128)

    def test_exact_raw_text_not_case_or_accent_normalized(self):
        result=inventory([('ação','AÇÃO'),('ação','ação')])
        self.assertEqual(result['unique_raw_texts'],3)
        self.assertEqual(result['full_partition_repeat_occurrences'],1)

    def test_rejects_empty_and_nontext(self):
        for pairs in ([], [('a',2)]):
            with self.assertRaises(ValueError):inventory(pairs)

    def test_committed_inventory_reconciles(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        prior_raw=(audit/'assin2-quantization-v1.json').read_bytes()
        prior=strict_json(prior_raw)
        report=strict_json((audit/'assin2-batch-reuse-v1.json').read_bytes())
        self.assertEqual(report['prior_report_sha256'],sha(prior_raw))
        self.assertIs(report['formal_qualification'],False)
        self.assertIs(report['promotion_eligible'],False)
        self.assertEqual(set(report['roles']),{'calibration','validation'})
        for role,rows in [('calibration',965),('validation',550)]:
            record=report['roles'][role]
            self.assertEqual(record['partition_sha256'],prior['partition_sha256'][role])
            self.assertEqual(record['rows'],rows)
            self.assertEqual(record['unique_pairs'],rows)
            self.assertEqual(record['text_occurrences'],2*rows)
            self.assertEqual(record['full_partition_repeat_occurrences'],2*rows-record['unique_raw_texts'])
            self.assertEqual(set(record['batch_sizes']),{'64','256'})
            for batch in record['batch_sizes'].values():
                shared=batch['batch_shared_repeat_occurrences']
                self.assertLessEqual(shared,record['full_partition_repeat_occurrences'])
                self.assertEqual(set(batch['workers']),{'4','16'})
                for worker in batch['workers'].values():
                    local=worker['worker_local_repeat_occurrences']
                    self.assertGreaterEqual(local,worker['premise_repeat_occurrences']+worker['hypothesis_repeat_occurrences'])
                    self.assertEqual(local+worker['cross_worker_additional_repeat_occurrences'],shared)
                    self.assertGreaterEqual(worker['cross_worker_additional_repeat_occurrences'],0)


if __name__=='__main__':
    unittest.main()
