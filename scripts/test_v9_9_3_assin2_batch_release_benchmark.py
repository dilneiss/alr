import json
import unittest
from pathlib import Path

from v9_9_3_assin2_batch_release_benchmark import CONFIGS, FIELDS, key, summarize, validate_capture, verify_report
from v9_9_3_audit_dev_partitions import sha


def capture(config, i=0):
    mode,size,workers=config
    return dict(timing=dict(mode=mode,batch_size=size,workers=workers,rows=550,iterations=5500,
                            exact_predictions=5500,batches=((550+size-1)//size)*10,load_ns=1000,
                            setup_ns=100,batch_p50_ns=100+i,batch_p95_ns=200+i,batch_p99_ns=300+i,
                            elapsed_ns=5500000,throughput_per_second=1000000),
                memory=dict(rss_samples=10,sampled_peak_rss_bytes=1000+i,sampled_windows_peak_working_set_bytes=2000))


class BatchReleaseTests(unittest.TestCase):
    def test_inventory_and_summary(self):
        self.assertEqual(len(CONFIGS),13)
        self.assertEqual(len({key(c) for c in CONFIGS}),13)
        for config in CONFIGS:
            runs=[capture(config,i) for i in range(3)]
            result=summarize(runs,config)
            self.assertEqual(result['batch_p50_ns'],101)
            self.assertEqual(result['max_sampled_rss_bytes'],1002)
            self.assertEqual(set(result),set(FIELDS)|{'max_sampled_rss_bytes'})

    def test_rejects_bad_work_and_timing(self):
        config=CONFIGS[-1]
        for field,value in [('batches',1),('exact_predictions',5499),('workers',0),('batch_p99_ns',99),
                            ('throughput_per_second',True),('elapsed_ns',0),('setup_ns',-1)]:
            row=capture(config);row['timing'][field]=value
            with self.subTest(field=field),self.assertRaises(ValueError):validate_capture(row,config)

    def test_rejects_incomplete_runs_and_memory(self):
        config=CONFIGS[0]
        with self.assertRaises(ValueError):summarize([capture(config)],config)
        for field,value in [('rss_samples',0),('sampled_peak_rss_bytes',-1),('sampled_windows_peak_working_set_bytes',2)]:
            row=capture(config);row['memory'][field]=value
            with self.subTest(field=field),self.assertRaises(ValueError):validate_capture(row,config)

    def report_fixture(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        prior_raw=(audit/'assin2-pool-replay-v1.json').read_bytes();prior=json.loads(prior_raw)
        variants={}
        for width in ('int8','int16'):
            runs={key(c):[capture(c,i) for i in range(3)] for c in CONFIGS}
            variants[width]=dict(bundle_sha256=prior['variants'][width]['bundle_sha256'],parity=prior['variants'][width],runs=runs,
                                 medians={key(c):summarize(runs[key(c)],c) for c in CONFIGS})
        report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                    reused_validation=True,profile='compact',rounds=3,configurations=[list(c) for c in CONFIGS],
                    decision_comparisons=81810,probability_comparisons=163620,rejected_controls=78,binary_sha256='f'*64,
                    reference_sha256=prior['reference_sha256'],script_sha256='e'*64,prior_report_sha256=sha(prior_raw),
                    binary_bytes=1000,variants=variants)
        return report,prior_raw

    def test_complete_report_reconciles(self):
        report,prior=self.report_fixture();result=verify_report(json.dumps(report).encode(),prior)
        self.assertEqual(result['runs'],78)
        self.assertEqual(result['exact_predictions'],429000)

    def test_committed_release_report_reconciles(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        result=verify_report((audit/'assin2-batch-release-v1.json').read_bytes(),(audit/'assin2-pool-replay-v1.json').read_bytes())
        self.assertEqual(result['runs'],78)
        self.assertEqual(result['exact_predictions'],429000)
        self.assertFalse(result['formal_qualification'])

    def test_rejects_report_tampering(self):
        for mutation in ('summary','missing','identity','qualification','parity','parity_matrix'):
            report,prior=self.report_fixture();variant=report['variants']['int8']
            if mutation=='summary': variant['medians']['scalar-1-1']['batch_p99_ns']+=1
            elif mutation=='missing':del variant['runs']['scalar-1-1']
            elif mutation=='identity':variant['bundle_sha256']='0'*64
            elif mutation=='qualification':report['promotion_eligible']=True
            elif mutation=='parity_matrix':variant['parity']['roles']['validation']['compact']['runs']['64']['4']['changed_decisions']=1
            else:report['decision_comparisons']-=1
            with self.subTest(mutation=mutation),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),prior)


if __name__=='__main__':
    unittest.main()
