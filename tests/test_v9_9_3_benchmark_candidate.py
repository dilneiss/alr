import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_benchmark_candidate import percentile,summarize


class BenchmarkCandidateTests(unittest.TestCase):
    def test_percentiles_and_missing_memory_samples(self):
        self.assertEqual(percentile([1,2,3,4],.5),2)
        self.assertEqual(percentile([1,2,3,4],.95),4)
        result=summarize([dict(questions=5,wall_ms=10,engine_ms=2,peak_working_set_bytes=None)])
        self.assertEqual(result['questions'],5)
        self.assertEqual(result['peak_working_set_bytes']['samples'],0)

    def test_rejects_invalid_samples(self):
        for samples in ([],[-1],[float('nan')]):
            with self.assertRaises(ValueError):percentile(samples,.5)


if __name__=='__main__':unittest.main()
