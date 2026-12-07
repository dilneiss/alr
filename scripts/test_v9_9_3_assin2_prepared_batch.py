import json
import unittest
from pathlib import Path

from v9_9_3_assin2_prepared_batch_replay import verify_report as verify_replay
from v9_9_3_assin2_prepared_phase_profile import verify_report as verify_profile


class PreparedBatchEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.audit = Path(__file__).resolve().parents[1] / 'data/audit/v9/v9.9.3'

    def read(self, name):
        return (self.audit / name).read_bytes()

    def replay(self, raw):
        return verify_replay(raw, *[self.read(n) for n in (
            'assin2-batch-replay-v1.json', 'assin2-parallel-batch-replay-v1.json',
            'assin2-pool-arena-v1.json', 'assin2-shared-batch-v1.json')])

    def profile(self, raw):
        return verify_profile(raw, self.read('assin2-pool-phase-debug-v1.json'))

    def test_committed_prepared_replay(self):
        result = self.replay(self.read('assin2-prepared-batch-v1.json'))
        self.assertEqual(result['decision_comparisons'], 81810)
        self.assertEqual(result['probability_comparisons'], 163620)
        self.assertEqual(result['rejected_controls'], 78)

    def test_committed_prepared_profile(self):
        raw = self.read('assin2-prepared-phase-debug-v1.json')
        result = self.profile(raw)
        self.assertEqual(result['exact_predictions'], 132000)
        self.assertEqual(result['profiles'], 24)
        self.assertFalse(result['formal_qualification'])
        self.assertEqual(json.loads(raw)['binary_sha256'], json.loads(self.read('assin2-prepared-batch-v1.json'))['binary_sha256'])

    def test_replay_rejects_wrong_wave_limit_and_predecessor(self):
        report = json.loads(self.read('assin2-prepared-batch-v1.json'))
        for field, value in [('prepare_wave_limit', 33), ('shared_report_sha256', '0'*64), ('promotion_eligible', True)]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.replay(json.dumps(dict(report, **{field: value})).encode())

    def test_profile_rejects_inconsistent_timing_and_cache_admission(self):
        for change in ('timing', 'admission', 'inventory', 'promotion'):
            report = json.loads(self.read('assin2-prepared-phase-debug-v1.json'))
            run = report['variants']['int8']['runs']['64-4']['prepared']
            if change == 'timing':
                run['record']['samples'][0]['total_ns'] = 0
            elif change == 'admission':
                run['record']['samples'][0]['cache_payload_bytes'] += 1
                run['summary']['cache_payload_bytes'] += 1
            elif change == 'inventory':
                run['record']['samples'].pop()
            else:
                report['formal_qualification'] = True
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.profile(json.dumps(report).encode())


if __name__ == '__main__':
    unittest.main()
