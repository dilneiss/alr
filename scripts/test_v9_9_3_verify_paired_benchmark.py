import json
import unittest
from pathlib import Path

from v9_9_3_verify_paired_benchmark import verify_report, strict_json


class PairedEvidenceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        cls.raw = (audit/'assin2-scratch-benchmark-v1.json').read_bytes()
        cls.prior = (audit/'assin2-parallel-benchmark-v1.json').read_bytes()

    def test_committed_evidence_reconciles(self):
        result = verify_report(self.raw, self.prior)
        self.assertEqual(result['runs'], 60)
        self.assertEqual(result['exact_predictions'], 330000)
        self.assertFalse(result['formal_qualification'])

    def test_complete_paired_evidence_chain_reconciles(self):
        audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        names = ('assin2-parallel-benchmark-v1.json', 'assin2-scratch-benchmark-v1.json',
                 'assin2-structural-scratch-v1.json', 'assin2-packed-release-v1.json',
                 'assin2-short-hash-v1.json')
        for predecessor, successor in zip(names, names[1:]):
            with self.subTest(report=successor):
                result = verify_report((audit/successor).read_bytes(), (audit/predecessor).read_bytes())
                self.assertEqual(result['runs'], 60)
                self.assertEqual(result['exact_predictions'], 330000)
                self.assertFalse(result['formal_qualification'])

    def test_rejects_tampered_summary(self):
        for key in ('p50_ns', 'max_sampled_rss_bytes', 'throughput_per_second'):
            report = json.loads(self.raw)
            report['variants']['int8']['medians']['1']['candidate'][key] *= 2
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_report(json.dumps(report).encode(), self.prior)

    def test_rejects_bad_round_or_memory(self):
        for key, value in [('rss_samples', 0), ('sampled_peak_rss_bytes', -1), ('sampled_windows_peak_working_set_bytes', 1)]:
            report = json.loads(self.raw)
            report['variants']['int16']['runs']['8']['candidate'][0]['memory'][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_report(json.dumps(report).encode(), self.prior)
        report = json.loads(self.raw)
        report['variants']['int8']['runs']['1']['baseline'].pop()
        with self.assertRaises(ValueError):
            verify_report(json.dumps(report).encode(), self.prior)

    def test_rejects_broken_provenance_or_policy(self):
        for key, value in [('prior_report_sha256', '0'*64), ('formal_qualification', True), ('baseline_sha256', 'f'*64)]:
            report = json.loads(self.raw)
            report[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_report(json.dumps(report).encode(), self.prior)
        for raw in (b'{"schema":1,"schema":2}', b'{"number":NaN}'):
            with self.assertRaises(ValueError):
                strict_json(raw)


if __name__ == '__main__':
    unittest.main()
