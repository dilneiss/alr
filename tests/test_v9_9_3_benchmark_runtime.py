import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_benchmark_runtime import paired_summary


def row(sid, signature='same', latency=10):
    return dict(scenario_id=sid, request_sha256=sid, questions=5,
                profile='fast', answer_signature=signature,
                wall_ms=latency, engine_ms=latency)


class BenchmarkRuntimeTests(unittest.TestCase):
    def test_stratifies_changed_output_and_matches_ids(self):
        result = paired_summary([row('a'), row('b')],
                                [row('b', 'changed', 1), row('a', latency=20)])
        self.assertEqual(result['unchanged_output']['scenario_ids'], ['a'])
        self.assertEqual(result['unchanged_output']['engine_ms']['after_over_before_p50'], 2)
        self.assertEqual(result['changed_output']['engine_ms']['after_over_before_p50'], .1)

    def test_zero_baseline_is_not_a_speedup(self):
        result = paired_summary([row('a', latency=0)], [row('a')])
        metric = result['unchanged_output']['engine_ms']
        self.assertIsNone(metric['after_over_before_p50'])
        self.assertEqual(metric['zero_baseline_samples'], 1)
        self.assertEqual(result['changed_output']['requests'], 0)

    def test_rejects_invalid_inventory_and_latency(self):
        for a, b in [([row('a')], [row('b')]),
                     ([row('a'), row('a')], [row('a')]),
                     ([row('a')], [dict(row('a'), profile='balanced')]),
                     ([row('a')], [dict(row('a'), request_sha256='other')]),
                     ([row('a')], [row('a', latency=float('nan'))])]:
            with self.assertRaises(ValueError):
                paired_summary(a, b)


if __name__ == '__main__':
    unittest.main()
