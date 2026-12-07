import unittest

from v9_9_3_assin2_parallel_benchmark import validate_parallel


class ParallelBenchmarkTests(unittest.TestCase):
    def test_reconciles_uneven_work_distribution(self):
        record = dict(rows=3, iterations=30, workers=4, worker_counts=[8,8,7,7],
                      exact_predictions=30, load_ns=100, elapsed_ns=3000,
                      p50_ns=40, p95_ns=80, p99_ns=120, throughput_per_second=10_000_000.)
        self.assertEqual(validate_parallel([record],3,4),record)

    def test_rejects_incomplete_or_duplicate_work(self):
        record = dict(rows=3, iterations=30, workers=4, worker_counts=[8,8,7,7],
                      exact_predictions=30, load_ns=100, elapsed_ns=3000,
                      p50_ns=40, p95_ns=80, p99_ns=120, throughput_per_second=10_000_000.)
        for altered in (dict(record,worker_counts=[8,7,8,7]),dict(record,worker_counts=[8,8,7,6]),
                        dict(record,workers=3),dict(record,exact_predictions=29),dict(record,worker_counts=[8,8,7,True])):
            with self.assertRaises(ValueError):
                validate_parallel([altered],3,4)


if __name__ == '__main__':
    unittest.main()
