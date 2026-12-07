import json
import unittest
from pathlib import Path

from v9_9_3_assin2_adaptive_release import CONFIGS, MODES, NAMES, WORKLOADS, verify_report
from v9_9_3_assin2_batch_release_benchmark import summarize
from v9_9_3_audit_dev_partitions import sha


class AdaptiveReleaseTests(unittest.TestCase):
    def setUp(self):
        self.audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.inputs = [(self.audit/n).read_bytes() for n in NAMES]

    def fixture(self):
        debug, parity, prior, quant = map(json.loads, self.inputs)
        r = {k: debug[k] for k in ('schema', 'development_only', 'formal_qualification', 'promotion_eligible', 'runtime_artifact', 'prior_development_exposure', 'profile', 'policy', 'workloads', 'configurations', 'partition_sha256', 'sample_indices', 'row_costs', 'chunk_inventory')}
        r.update(build='release', train_only_benchmark=True, modes=list(MODES), rounds=3, debug_report_sha256=sha(self.inputs[0]),
                 parity_report_sha256=sha(self.inputs[1]), prior_report_sha256=sha(self.inputs[2]), quantization_report_sha256=sha(self.inputs[3]),
                 reference_sha256=parity['reference_sha256'], binary_sha256='a'*64, script_sha256='b'*64, binary_bytes=1000,
                 decision_comparisons=81810, probability_comparisons=163620, rejected_controls=78, variants={})
        for width, v in debug['variants'].items():
            workloads = {}
            for w in WORKLOADS:
                work = dict(runs={}, medians={}, profiles=v['workloads'][w])
                for size, workers in CONFIGS:
                    k = f'{size}-{workers}'; work['runs'][k] = {}; work['medians'][k] = {}
                    for mode in MODES:
                        captures = []
                        for i in range(3):
                            elapsed = 100000000+i*1000000
                            timing = dict(mode=mode, batch_size=size, workers=workers, rows=550, iterations=5500, exact_predictions=5500,
                                          batches=((550+size-1)//size)*10, load_ns=1000, setup_ns=100, elapsed_ns=elapsed,
                                          batch_p50_ns=100000, batch_p95_ns=200000, batch_p99_ns=300000, throughput_per_second=5500e9/elapsed)
                            captures.append(dict(timing=timing, memory=dict(rss_samples=10, sampled_peak_rss_bytes=1000000, sampled_windows_peak_working_set_bytes=1000000)))
                        work['runs'][k][mode] = captures
                        work['medians'][k][mode] = summarize(captures, (mode,size,workers))
                workloads[w] = work
            r['variants'][width] = dict(bundle_sha256=v['bundle_sha256'], parity=parity['variants'][width], workloads=workloads)
        return r

    def test_complete_synthetic_matrix(self):
        result = verify_report(json.dumps(self.fixture()).encode(), *self.inputs)
        self.assertEqual(result['runs'], 216)
        self.assertEqual(result['exact_predictions'], 1188000)
        self.assertEqual(result['profiled_predictions'], 132000)
        self.assertEqual(result['branch_checks'], 1440)
        self.assertEqual(result['balanced_batches'], 240)
        self.assertFalse(result['formal_qualification'])

    def test_committed_release_evidence(self):
        raw = (self.audit/'assin2-adaptive-release-v1.json').read_bytes()
        result = verify_report(raw, *self.inputs)
        self.assertEqual(result['runs'], 216)
        self.assertEqual(result['exact_predictions'], 1188000)
        self.assertEqual(result['profiled_predictions'], 132000)
        self.assertEqual(result['branch_checks'], 1440)
        self.assertEqual(result['balanced_batches'], 240)
        self.assertFalse(result['formal_qualification'])

    def test_rejects_timing_branch_and_source_mutations(self):
        for mutation in ('timing', 'rss', 'summary', 'mode', 'branch', 'source', 'binary', 'scope'):
            r = self.fixture(); w = r['variants']['int8']['workloads']['clustered']
            if mutation == 'timing': w['runs']['64-4']['adaptive'][0]['timing']['exact_predictions'] -= 1
            elif mutation == 'rss': w['runs']['64-4']['adaptive'][0]['memory']['rss_samples'] = 0
            elif mutation == 'summary': w['medians']['64-4']['adaptive']['batch_p99_ns'] += 1
            elif mutation == 'mode': w['runs']['64-4'].pop('balanced')
            elif mutation == 'branch': w['profiles']['64-4']['record']['samples'][0]['adaptive_balanced'] = False
            elif mutation == 'source': r['partition_sha256'] = '0'*64
            elif mutation == 'binary': r['binary_sha256'] = json.loads(self.inputs[0])['binary_sha256']
            else: r['promotion_eligible'] = True
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                verify_report(json.dumps(r).encode(), *self.inputs)


if __name__ == '__main__':
    unittest.main()
