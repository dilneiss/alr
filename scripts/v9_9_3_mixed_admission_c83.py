#!/usr/bin/env python3
"""Compare bounded offline CPU admission under fixed mixed offered load."""
import argparse
import json
import math
import statistics
import subprocess
from pathlib import Path

from v9_9_3_bench_frozen_relations_c76 import BASE_SHA, require, sha
from v9_9_3_build_evidence import source_snapshot

CAPS = (4, 8, 16, 32)
BURSTS = (1, 16, 32)
COUNTS = ('offered', 'completed', 'rejected', 'expired_queue', 'expired_running', 'verified', 'hot_verified')
TIMINGS = ('queue_p95_ms', 'latency_p50_ms', 'latency_p95_ms', 'hot_p95_ms', 'cold_p95_ms', 'service_p95_ms', 'offer_lag_p95_ms')


def validate(report, mode, round_id, source):
    require(report['source_snapshot'] == source and report['candidate_sha256'] == BASE_SHA, 'Identity mismatch')
    require(report['mode'] == mode and report['round'] == round_id, 'Wrong run')
    require(report['pacing'] == 'yield_driver', 'Wrong pacing')
    require(report['research_only'] and not report['formal_qualification'] and not report['action_authorized'], 'Wrong scope')
    rows = report['rows']
    require(sorted((r['burst'],r['cap']) for r in rows) == sorted((b,c) for b in BURSTS for c in CAPS), 'Phase inventory mismatch')
    for r in rows:
        require(all(type(r[k]) is int and r[k] >= 0 for k in COUNTS), 'Invalid count')
        require(r['offered'] == (64 if r['burst']==1 else 256), 'Offered load mismatch')
        require(r['offered'] == r['completed']+r['rejected']+r['expired_queue']+r['expired_running'], 'Incomplete outcome accounting')
        require(r['verified'] == r['completed']+r['expired_running'] and r['hot_verified'] <= r['verified'], 'Unverified inference')
        require(r['hot_verified'] <= r['offered']*3//4 and r['verified']-r['hot_verified'] <= r['offered']//4, 'Wrong workload mix')
        require(r['cache']['misses']==0 and r['cache']['hits']==2*r['hot_verified'], 'Cache accounting mismatch')
        require(all(r[k] is None or (math.isfinite(r[k]) and r[k]>=0) for k in TIMINGS), 'Invalid latency')
        require(math.isfinite(r['completed_rps']) and r['completed_rps']>=0, 'Invalid throughput')
        if r['completed']:
            require(0<=r['latency_p50_ms']<=r['latency_p95_ms']<=40, 'Completed latency exceeds deadline')
        else:
            require(r['latency_p50_ms'] is None and r['latency_p95_ms'] is None, 'Unexpected completed timings')


def aggregate(runs):
    result=[]
    for b in BURSTS:
        for c in CAPS:
            rows=[next(r for r in run['rows'] if r['burst']==b and r['cap']==c) for run in runs]
            summary=dict(burst=b,cap=c,offered=sum(r['offered'] for r in rows))
            for k in COUNTS[1:]: summary[k]=sum(r[k] for r in rows)
            for k in TIMINGS+('completed_rps',):
                values=[r[k] for r in rows if r[k] is not None];summary[k]=statistics.median(values) if values else None
            summary['success_fraction']=summary['completed']/summary['offered']
            result.append(summary)
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ('binary','base','build-source','output'):p.add_argument('--'+k,type=Path,required=True)
    p.add_argument('--profile',choices=('release','research'),required=True)
    a=p.parse_args();source=source_snapshot();binary=a.binary.resolve();base=a.base.resolve();pin=sha(binary.read_bytes())
    require(not a.output.exists() and sha(base.read_bytes())==BASE_SHA and a.build_source.read_text().strip()==source,'Invalid input binding')
    modes={};fixture=None
    for mode in ('f32','int8'):
        runs=[]
        for i in range(3):
            raw=subprocess.check_output([str(binary),str(base),mode,str(i)],timeout=180);r=json.loads(raw);validate(r,mode,i,source)
            if fixture is None:fixture=r['fixture_sha256']
            require(r['fixture_sha256']==fixture,'Fixture changed');runs.append(r)
            print(mode,i,[(x['burst'],x['cap'],x['completed'],x['rejected'],x['expired_queue']+x['expired_running']) for x in r['rows']],flush=True)
        modes[mode]=dict(runs=runs,summary=aggregate(runs))
    require(source_snapshot()==source and sha(base.read_bytes())==BASE_SHA and sha(binary.read_bytes())==pin,'Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,base_sha256=BASE_SHA,binary_sha256=pin,script_sha256=sha(Path(__file__).read_bytes()),profile=a.profile,pacing='yield_driver',fixture_sha256=fixture,modes=modes,limitations=['Offline Tokio scheduling simulation, not governed HTTP or actual C82 middleware.','32 transport slots, 4/8/16/32 worker caps, fixed 40 ms scheduled-arrival deadline; 75% prewarmed scoped hits, 25% explicit uncached bypass, not cold insertion.','One host, three processes per mode; thread scheduling and offered-arrival lag affect results. A dedicated yielding driver consumes CPU. Success latency excludes late and rejected jobs; compare completion fractions as well.','Running late work retains both slots and is verified. Reported expired_running is post hoc deadline classification, not measured HTTP response time. No default limit change.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')


if __name__=='__main__':main()
