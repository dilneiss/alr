import json
import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_pool_arena_benchmark import CONFIGS, VERSIONS, key, summarize, verify_report


class ArenaBenchmarkTests(unittest.TestCase):
    def setUp(self):
        audit = Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.baseline_raw = (audit/'assin2-batch-release-v1.json').read_bytes()
        self.arena_raw = (audit/'assin2-pool-arena-v1.json').read_bytes()
        baseline, arena = map(json.loads, (self.baseline_raw,self.arena_raw))
        variants = {}
        for width in ('int8','int16'):
            runs = {key(c):{v:baseline['variants'][width]['runs'][key(c)] for v in VERSIONS} for c in CONFIGS}
            medians = {key(c):{v:summarize(runs[key(c)][v],c) for v in VERSIONS} for c in CONFIGS}
            variants[width] = dict(bundle_sha256=baseline['variants'][width]['bundle_sha256'],parity=arena['variants'][width],runs=runs,medians=medians)
        self.fixture = dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                            profile='compact',rounds=3,configurations=[list(c) for c in CONFIGS],prior_report_sha256=sha(self.baseline_raw),arena_report_sha256=sha(self.arena_raw),
                            baseline_sha256=baseline['binary_sha256'],reference_sha256=arena['reference_sha256'],candidate_sha256='f'*64,script_sha256='e'*64,candidate_bytes=1000,variants=variants)

    def verify(self, report):
        return verify_report(json.dumps(report).encode(),self.baseline_raw,self.arena_raw)

    def test_complete_matrix(self):
        result=self.verify(self.fixture)
        self.assertEqual(result['runs'],48)
        self.assertEqual(result['exact_predictions'],264000)
        self.assertFalse(result['formal_qualification'])

    def test_committed_release_evidence(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        result=verify_report((audit/'assin2-pool-arena-release-v1.json').read_bytes(),self.baseline_raw,self.arena_raw)
        self.assertEqual(result['runs'],48)
        self.assertEqual(result['exact_predictions'],264000)
        self.assertFalse(result['formal_qualification'])

    def test_rejects_bad_identity_and_promotion(self):
        for field,value in [('prior_report_sha256','0'*64),('arena_report_sha256','0'*64),('candidate_sha256',self.fixture['baseline_sha256']),('promotion_eligible',True)]:
            with self.subTest(field=field),self.assertRaises(ValueError): self.verify(dict(self.fixture,**{field:value}))

    def test_rejects_summary_and_matrix_changes(self):
        for mutation in ('summary','run','parity','bundle'):
            report=json.loads(json.dumps(self.fixture));variant=report['variants']['int8']
            if mutation=='summary':variant['medians']['pool-64-4']['arena']['batch_p99_ns']+=1
            elif mutation=='run':variant['runs']['pool-64-4']['arena'].pop()
            elif mutation=='parity':variant['parity']['roles']['validation']['compact']['runs']['64']['4']['changed_decisions']=1
            else:variant['bundle_sha256']='0'*64
            with self.subTest(mutation=mutation),self.assertRaises(ValueError):self.verify(report)


if __name__=='__main__':
    unittest.main()
