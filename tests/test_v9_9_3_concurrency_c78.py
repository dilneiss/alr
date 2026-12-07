import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_bench_concurrency_c78 import BASE_SHA,validate


def fixture():
    rows=[]
    for clients in (1,8,32):
        for phase in ('uncached','hot_scoped'):
            hot=phase=='hot_scoped'; n=384 if hot else 192
            rows.append(dict(clients=clients,phase=phase,requests=n,verified=n,cache={'hits':2*n if hot else 0,'misses':0},p50_ms=1,p95_ms=2,p99_ms=3,wall_rps_including_verification=10))
    return dict(source_snapshot='source',candidate_sha256=BASE_SHA,mode='int8',research_only=True,formal_qualification=False,action_authorized=False,isolation={'hits':4,'misses':4,'entries':4},matrix_bytes=0,rows=rows)


class ConcurrencyContractTests(unittest.TestCase):
    def test_rejects_missing_phase_and_unverified_request(self):
        r=fixture(); validate(r,'int8','source')
        bad=copy.deepcopy(r);bad['rows'].pop()
        with self.assertRaises(ValueError):validate(bad,'int8','source')
        r['rows'][0]['verified']-=1
        with self.assertRaises(ValueError):validate(r,'int8','source')

    def test_rejects_cache_leak_and_hot_miss(self):
        r=fixture();r['isolation']['entries']=3
        with self.assertRaises(ValueError):validate(r,'int8','source')
        r=fixture();r['rows'][1]['cache']['misses']=1
        with self.assertRaises(ValueError):validate(r,'int8','source')

    def test_rejects_bad_timing_and_artifact_identity(self):
        r=fixture();r['rows'][0]['p95_ms']=float('nan')
        with self.assertRaises(ValueError):validate(r,'int8','source')
        r=fixture();r['candidate_sha256']='wrong'
        with self.assertRaises(ValueError):validate(r,'int8','source')
