import json
import unittest
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_prepared_batch_benchmark import CONFIGS, MODES, NAMES, key, summarize, verify_report
from v9_9_3_assin2_prepared_phase_profile import verify_report as verify_profile
from test_v9_9_3_assin2_batch_release_benchmark import capture


class PreparedBatchBenchmarkTests(unittest.TestCase):
    def setUp(self):
        self.audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        self.shared_raw=(self.audit/NAMES[0]).read_bytes()
        self.prior_raw=(self.audit/NAMES[4]).read_bytes()
        shared=json.loads(self.shared_raw)
        variants={}
        for width in ('int8','int16'):
            runs={key(c):{m:[capture((m,*c),i) for i in range(3)] for m in MODES} for c in CONFIGS}
            medians={key(c):{m:summarize(runs[key(c)][m],(m,*c)) for m in MODES} for c in CONFIGS}
            variants[width]=dict(bundle_sha256=shared['variants'][width]['bundle_sha256'],parity=shared['variants'][width],runs=runs,medians=medians)
        self.fixture=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                          reused_validation=True,profile='compact',rounds=3,modes=list(MODES),configurations=[list(c) for c in CONFIGS],
                          shared_report_sha256=sha(self.shared_raw),prior_release_sha256=sha(self.prior_raw),reference_sha256=shared['reference_sha256'],
                          decision_comparisons=81810,probability_comparisons=163620,rejected_controls=78,binary_sha256='f'*64,script_sha256='e'*64,binary_bytes=1000,variants=variants)

    def verify(self, report):
        return verify_report(json.dumps(report).encode(),self.shared_raw,self.prior_raw)

    def test_complete_matrix(self):
        result=self.verify(self.fixture)
        self.assertEqual(result['runs'],90)
        self.assertEqual(result['exact_predictions'],495000)
        self.assertFalse(result['formal_qualification'])

    def test_committed_release_evidence(self):
        result=verify_report((self.audit/'assin2-prepared-batch-release-v1.json').read_bytes(),self.shared_raw,self.prior_raw)
        self.assertEqual(result['runs'],90)
        self.assertEqual(result['exact_predictions'],495000)
        self.assertFalse(result['formal_qualification'])

    def test_release_phase_evidence_matches_benchmark_binary(self):
        raw=(self.audit/'assin2-prepared-phase-release-v1.json').read_bytes()
        result=verify_profile(raw,(self.audit/'assin2-pool-phase-debug-v1.json').read_bytes())
        self.assertEqual(result['exact_predictions'],132000)
        self.assertEqual(result['profiles'],24)
        self.assertFalse(result['formal_qualification'])
        phase=json.loads(raw)
        self.assertEqual(phase['build'],'release')
        self.assertEqual(phase['binary_sha256'],json.loads((self.audit/'assin2-prepared-batch-release-v1.json').read_bytes())['binary_sha256'])

    def test_rejects_bad_identity_and_qualification(self):
        for field,value in [('shared_report_sha256','0'*64),('prior_release_sha256','0'*64),('binary_sha256',json.loads(self.shared_raw)['binary_sha256']),('promotion_eligible',True),('rejected_controls',77)]:
            with self.subTest(field=field),self.assertRaises(ValueError): self.verify(dict(self.fixture,**{field:value}))

    def test_rejects_wrong_modes_and_inconsistent_measurements(self):
        for mutation in ('summary','run','mode','parity','bundle','boolean'):
            report=json.loads(json.dumps(self.fixture));v=report['variants']['int8']
            if mutation=='summary':v['medians']['64-4']['prepared']['batch_p99_ns']+=1
            elif mutation=='run':v['runs']['64-4']['prepared'].pop()
            elif mutation=='mode':v['runs']['64-4']['prepared'][0]['timing']['mode']='pool'
            elif mutation=='parity':v['parity']['roles']['validation']['compact']['runs']['64']['4']['changed_decisions']=1
            elif mutation=='bundle':v['bundle_sha256']='0'*64
            else:v['medians']['64-4']['prepared']['batch_p99_ns']=True
            with self.subTest(mutation=mutation),self.assertRaises(ValueError):self.verify(report)


if __name__=='__main__':
    unittest.main()
