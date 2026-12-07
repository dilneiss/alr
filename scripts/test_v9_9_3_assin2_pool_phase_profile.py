import json
import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_pool_phase_profile import CONFIGS, MODES, NAMES, TIMES, COUNTS, chunk_inventory, key, validate_profile, verify_report
from v9_9_3_assin2_shared_batch_replay import verify_report as verify_shared


def make_record(config, mode, chunks):
    samples=[]
    for chunk in chunks*10:
        sample={k:0 for k in TIMES+COUNTS}
        sample.update(rows=chunk['rows'],active_workers=chunk['active_workers'],validate_ns=10,dispatch_ns=100,
                      collect_ns=300,assemble_ns=10,worker_compute_sum_ns=100*chunk['active_workers'],worker_compute_max_ns=100,total_ns=600)
        if mode=='shared':
            entries=chunk['eligible_repeated_texts']
            sample.update(cache_count_ns=30,cache_prepare_ns=100,cache_candidates=entries,cache_entries=entries,
                          cached_occurrences=chunk['eligible_occurrences'],cache_payload_bytes=entries*32)
        samples.append(sample)
    rows=sum(c['rows'] for c in chunks)
    return dict(mode=mode,batch_size=config[0],workers=config[1],rows=rows,exact_predictions=rows*10,load_ns=1000,samples=samples)


class PhaseProfileTests(unittest.TestCase):
    def test_exact_reuse_and_worker_partition(self):
        rows=[('a','b'),('b','a'),('a','c'),('x','x'),('á'*1025,'á'*1025)]
        inventory=chunk_inventory(rows,4,3)
        self.assertEqual(inventory,[dict(rows=4,active_workers=2,eligible_repeated_texts=3,eligible_occurrences=7),
                                    dict(rows=1,active_workers=1,eligible_repeated_texts=0,eligible_occurrences=0)])
        record=make_record((4,3),'shared',inventory)
        summary=validate_profile(record,(4,3),'shared',inventory)
        self.assertEqual(summary['rows'],50)
        self.assertEqual(summary['reused_occurrences'],40)
        self.assertEqual(summary['batches'],20)

    def test_rejects_bad_phase_and_worker_timings(self):
        config=(64,4);chunks=chunk_inventory([('a','a')]*64,*config)
        for field,value in [('total_ns',1),('worker_compute_max_ns',700),('worker_compute_sum_ns',10000),('active_workers',3),('cache_entries',2),('cache_payload_bytes',1048577),('cached_occurrences',1),('cache_candidates',True)]:
            record=make_record(config,'shared',chunks);record['samples'][0][field]=value
            with self.subTest(field=field),self.assertRaises(ValueError):validate_profile(record,config,'shared',chunks)

    def test_uncached_mode_cannot_claim_cache_work(self):
        config=(64,4);chunks=chunk_inventory([('a','a')]*64,*config)
        record=make_record(config,'pool',chunks);record['samples'][0]['cache_count_ns']=1
        with self.assertRaises(ValueError):validate_profile(record,config,'pool',chunks)

    def fixture(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3';prior_raw,reuse_raw=[(audit/n).read_bytes() for n in (NAMES[0],NAMES[2])]
        prior,reuse=map(json.loads,(prior_raw,reuse_raw));rows=[(str(i),str(i+550)) for i in range(550)]
        inventory={key(c):chunk_inventory(rows,*c) for c in CONFIGS};variants={}
        for width in ('int8','int16'):
            runs={}
            for c in CONFIGS:
                k=key(c);runs[k]={}
                for mode in MODES:
                    record=make_record(c,mode,inventory[k]);runs[k][mode]=dict(record=record,summary=validate_profile(record,c,mode,inventory[k]))
            variants[width]=dict(bundle_sha256=prior['variants'][width]['bundle_sha256'],runs=runs)
        report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                    profile='compact',configurations=[list(c) for c in CONFIGS],modes=list(MODES),prior_report_sha256=sha(prior_raw),reuse_report_sha256=sha(reuse_raw),
                    partition_sha256=reuse['roles']['validation']['partition_sha256'],build='debug',binary_sha256='f'*64,script_sha256='e'*64,chunk_inventory=inventory,variants=variants)
        return report,prior_raw,reuse_raw

    def test_complete_report_and_tampering(self):
        report,prior,reuse=self.fixture();result=verify_report(json.dumps(report).encode(),prior,reuse)
        self.assertEqual(result['exact_predictions'],88000)
        for change in ('summary','missing','bundle','promotion','eligibility'):
            report,prior,reuse=self.fixture();v=report['variants']['int8']
            if change=='summary':v['runs']['64-4']['shared']['summary']['total_ns']+=1
            elif change=='missing':v['runs']['64-4']['shared']['record']['samples'].pop()
            elif change=='bundle':v['bundle_sha256']='0'*64
            elif change=='promotion':report['promotion_eligible']=True
            else:report['chunk_inventory']['64-4'][0]['eligible_occurrences']=1
            with self.subTest(change=change),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),prior,reuse)

    def test_committed_debug_report_and_frozen_reference_parity(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        raw=(audit/'assin2-pool-phase-debug-v1.json').read_bytes()
        result=verify_report(raw,(audit/NAMES[0]).read_bytes(),(audit/NAMES[2]).read_bytes())
        self.assertEqual(result['exact_predictions'],88000)
        profile=json.loads(raw)
        self.assertEqual(profile['build'],'debug')
        parity_raw=(audit/'assin2-pool-phase-parity-v1.json').read_bytes()
        parity=verify_shared(parity_raw,*[(audit/name).read_bytes() for name in ('assin2-batch-replay-v1.json','assin2-parallel-batch-replay-v1.json','assin2-pool-arena-v1.json')])
        self.assertEqual(parity['decision_comparisons'],81810)
        self.assertEqual(parity['probability_comparisons'],163620)
        self.assertEqual(parity['rejected_controls'],78)
        shared=json.loads((audit/'assin2-shared-batch-v1.json').read_bytes())
        current=json.loads(parity_raw)
        self.assertEqual(profile['binary_sha256'],current['binary_sha256'])
        self.assertNotEqual(current['binary_sha256'],shared['binary_sha256'])
        self.assertEqual(current['variants'],shared['variants'])


if __name__=='__main__':
    unittest.main()
