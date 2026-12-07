#!/usr/bin/env python3
"""Compare bounded cold-cache burst behavior on the unchanged frozen artifact."""
import argparse
import json
import statistics
import subprocess
from pathlib import Path

from v9_9_3_bench_frozen_relations_c76 import BASE_SHA, require, sha
from v9_9_3_build_evidence import source_snapshot


def validate(report, source, mode):
    require(report['source_snapshot']==source and report['candidate_sha256']==BASE_SHA and report['mode']==mode,'Probe binding mismatch')
    require(report['research_only'] and not report['formal_qualification'] and not report['action_authorized'],'Scope mismatch')
    require([(r['clients'],r['distinct']) for r in report['rows']]==[(n,d) for n in (8,32) for d in (False,True)],'Phase mismatch')
    for row in report['rows']:
        require(row['requests']==8*row['clients']==row['hits']+row['misses'],'Request accounting mismatch')
        require(row['misses']>=8 and (not row['distinct'] or row['misses']==row['requests']),'Invalid cold misses')


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ('baseline','baseline-source','candidate','base','output'):p.add_argument('--'+k,type=Path,required=True)
    a=p.parse_args();source=source_snapshot();base=a.base.resolve();require(not a.output.exists() and sha(base.read_bytes())==BASE_SHA,'Invalid input')
    binaries={'baseline':(a.baseline.resolve(),a.baseline_source.read_text().strip()),'candidate':(a.candidate.resolve(),source)}
    pins={k:sha(v[0].read_bytes()) for k,v in binaries.items()};modes={}
    for mode in ('f32','int8'):
        runs={k:[] for k in binaries}
        for i in range(3):
            for k in (list(binaries) if i%2==0 else list(reversed(binaries))):
                exe,src=binaries[k];raw=subprocess.check_output([str(exe),str(base),mode],timeout=180);r=json.loads(raw);validate(r,src,mode);runs[k].append(r['rows']);print(mode,k,i,[(x['clients'],x['distinct'],x['misses'],round(x['median_batch_ms'],2)) for x in r['rows']],flush=True)
        rows=[]
        for j in range(4):
            before=[x[j] for x in runs['baseline']];after=[x[j] for x in runs['candidate']];row=dict(clients=before[0]['clients'],distinct=before[0]['distinct'])
            for metric in ('misses','median_batch_ms','p50_ms','p95_ms'):
                row[metric]={k:statistics.median(x[metric] for x in vals) for k,vals in [('baseline',before),('candidate',after)]}
            rows.append(row)
        modes[mode]={'runs':runs,'comparison':rows}
    require(source_snapshot()==source and sha(base.read_bytes())==BASE_SHA and all(sha(v[0].read_bytes())==pins[k] for k,v in binaries.items()),'Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=BASE_SHA,source_snapshot_sha256=source,binary_sha256=pins,binary_source={k:v[1] for k,v in binaries.items()},modes=modes,profile='research',limitations=['Eight synchronized cold bursts per phase, three processes per mode/version. Authored text only, fixed host; not production HTTP.','Misses count encoder computations; wall includes thread creation and output verification. Latency excludes verification.','Distinct keys can contend on bounded lock stripes. No claim of universal speedup or production qualification.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')


if __name__=='__main__':main()
