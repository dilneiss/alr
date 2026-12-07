import unittest
import json
from pathlib import Path

from v9_9_3_assin2_profile_release_benchmark import PROFILES, WORKERS, profile_order, pareto_frontier, summarize_runs, verify_report
from v9_9_3_audit_dev_partitions import sha


class ProfileBenchmarkTests(unittest.TestCase):
    def test_rotating_order_balances_positions(self):
        orders=[profile_order(i) for i in range(3)]
        for position in range(3):
            self.assertEqual(set(order[position] for order in orders),set(PROFILES))

    def test_frontier_keeps_tradeoffs_and_ties(self):
        def row(t,p,r):
            return dict(throughput_per_second=t,p99_ns=p,max_sampled_rss_bytes=r)
        summaries={'compact':row(100,20,50),'short-hash':row(90,21,50),'performance':row(120,15,80)}
        self.assertEqual(pareto_frontier(summaries),['compact','performance'])
        summaries['short-hash']=summaries['compact'].copy()
        self.assertEqual(pareto_frontier(summaries),sorted(PROFILES))

    def fixture(self):
        return {p:[dict(timing=dict(rows=550,iterations=5500,workers=1,worker_counts=[5500],exact_predictions=5500,
                                    load_ns=1000,elapsed_ns=550000, p50_ns=50+i,p95_ns=80+i,p99_ns=90+i,throughput_per_second=10000000),
                        memory=dict(rss_samples=4,sampled_peak_rss_bytes=100+i,sampled_windows_peak_working_set_bytes=200))
                    for i in range(3)] for p in PROFILES}

    def test_summary_reconciles_medians_and_maxima(self):
        result=summarize_runs(self.fixture(),1)
        self.assertEqual(result['compact']['p50_ns'],51)
        self.assertEqual(result['compact']['max_sampled_rss_bytes'],102)

    def test_incomplete_or_invalid_run_rejected(self):
        runs=self.fixture();runs['compact'].pop()
        with self.assertRaises(ValueError):summarize_runs(runs,1)
        runs=self.fixture();runs['compact'][0]['memory']['rss_samples']=0
        with self.assertRaises(ValueError):summarize_runs(runs,1)
        runs=self.fixture();runs['compact'][0]['timing']['exact_predictions']=5499
        with self.assertRaises(ValueError):summarize_runs(runs,1)

    def report_fixture(self):
        prior_raw=(Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3/assin2-lookup-profiles-v1.json').read_bytes()
        prior=json.loads(prior_raw)
        variants={}
        for width in ('int8','int16'):
            runs={}
            for n in WORKERS:
                captures=self.fixture()
                for rows in captures.values():
                    for r in rows:
                        r['timing']['workers']=n
                        r['timing']['worker_counts']=[len(range(i,5500,n)) for i in range(n)]
                runs[str(n)]=captures
            medians={n:summarize_runs(c,int(n)) for n,c in runs.items()}
            variants[width]=dict(bundle_sha256=prior['variants'][width]['layouts']['compact']['bundle_sha256'],runs=runs,medians=medians,pareto={n:pareto_frontier(s) for n,s in medians.items()})
        report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                    profiles=list(PROFILES),workers=list(WORKERS),rounds=3,binary_sha256='f'*64,reference_sha256=prior['reference_sha256'],
                    script_sha256='e'*64,prior_report_sha256=sha(prior_raw),binary_bytes=1000,explicit_decision_comparisons=18180,
                    explicit_probability_comparisons=36360,variants=variants)
        return report,prior_raw

    def test_saved_report_reconciles_complete_inventory(self):
        report,prior=self.report_fixture()
        result=verify_report(json.dumps(report).encode(),prior)
        self.assertEqual(result['runs'],90)
        self.assertEqual(result['exact_predictions'],495000)
        self.assertFalse(result['formal_qualification'])

    def test_committed_release_evidence_reconciles(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        result=verify_report((audit/'assin2-profile-release-v1.json').read_bytes(),(audit/'assin2-lookup-profiles-v1.json').read_bytes())
        self.assertEqual(result['runs'],90)
        self.assertEqual(result['exact_predictions'],495000)
        self.assertFalse(result['formal_qualification'])

    def test_saved_report_rejects_tampering(self):
        for field in ('summary','frontier','identity','qualification'):
            report,prior=self.report_fixture()
            if field=='summary': report['variants']['int8']['medians']['1']['compact']['p99_ns']+=1
            elif field=='frontier': report['variants']['int8']['pareto']['1']=[]
            elif field=='identity': report['variants']['int8']['bundle_sha256']='0'*64
            else: report['promotion_eligible']=True
            with self.subTest(field=field),self.assertRaises(ValueError): verify_report(json.dumps(report).encode(),prior)


if __name__=='__main__':
    unittest.main()
