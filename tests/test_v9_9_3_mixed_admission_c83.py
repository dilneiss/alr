import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_mixed_admission_c83 import BASE_SHA, BURSTS, CAPS, TIMINGS, aggregate, validate


def fixture():
    rows=[]
    for b in BURSTS:
        for c in CAPS:
            n=64 if b==1 else 256
            rows.append(dict(burst=b,cap=c,offered=n,completed=n-4,rejected=1,expired_queue=2,expired_running=1,verified=n-3,hot_verified=3*n//4-2,cache={'hits':2*(3*n//4-2),'misses':0},completed_rps=50,**dict.fromkeys(TIMINGS,1.0)))
    return dict(source_snapshot='source',candidate_sha256=BASE_SHA,mode='int8',round=0,pacing='yield_driver',research_only=True,formal_qualification=False,action_authorized=False,rows=rows)


class MixedAdmissionTests(unittest.TestCase):
    def test_complete_accounting_and_aggregate(self):
        r=fixture();validate(r,'int8',0,'source')
        first=aggregate([r,r,r])[0]
        self.assertEqual(first['offered'],192)
        self.assertEqual(first['completed'],180)
        self.assertEqual(first['success_fraction'],.9375)

    def test_rejects_missing_or_unverified_outcomes(self):
        r=fixture();r['rows'][0]['completed']-=1
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')
        r=fixture();r['rows'][0]['verified']-=1
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')
        r=fixture();r['rows'].pop()
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')

    def test_rejects_late_success_cache_leak_and_wrong_identity(self):
        r=fixture();r['rows'][0]['latency_p95_ms']=41
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')
        r=fixture();r['rows'][0]['cache']['misses']=1
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')
        r=fixture();r['rows'][0]['hot_verified']=r['rows'][0]['offered']
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')
        r=fixture();r['candidate_sha256']='wrong'
        with self.assertRaises(ValueError):validate(r,'int8',0,'source')
