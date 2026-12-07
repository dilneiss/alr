#!/usr/bin/env python3
"""Bound offline release concurrency reports to frozen model and exact source."""
import argparse
import json
import math
import platform
import subprocess
import tempfile
import time
from pathlib import Path

import psutil
from v9_9_3_bench_frozen_relations_c76 import BASE_SHA, require, sha
from v9_9_3_build_evidence import source_snapshot


def validate(report, mode, source):
    require(report['source_snapshot']==source and report['candidate_sha256']==BASE_SHA and report['mode']==mode,'Wrong probe identity')
    require(report['research_only'] and not report['formal_qualification'] and not report['action_authorized'],'Wrong scope')
    iso=report['isolation'];require((iso['hits'],iso['misses'],iso['entries'])==(4,4,4),'Scope isolation mismatch')
    require([(r['clients'],r['phase']) for r in report['rows']]==[(n,p) for n in (1,8,32) for p in ('uncached','hot_scoped')],'Wrong phase inventory')
    for row in report['rows']:
        hot=row['phase']=='hot_scoped';n=384 if hot else 192
        require(row['requests']==row['verified']==n,'Missing or unverified request')
        require(row['cache']['misses']==0 and row['cache']['hits']==(2*n if hot else 0),'Cache counter mismatch')
        a,b,c=(row[k] for k in ('p50_ms','p95_ms','p99_ms'))
        require(all(math.isfinite(x) for x in (a,b,c,row['wall_rps_including_verification'])) and 0<a<=b<=c and row['wall_rps_including_verification']>0,'Invalid timings')
    require(report['matrix_bytes']==0 if mode=='int8' else report['matrix_bytes']>0,'Wrong memory accounting')


def run(binary, base, mode, source):
    with tempfile.TemporaryFile() as out,tempfile.TemporaryFile() as err:
        proc=subprocess.Popen([str(binary),str(base),mode],stdout=out,stderr=err);start=time.perf_counter();peak=0
        try:
            watch=psutil.Process(proc.pid)
            while proc.poll() is None:
                if time.perf_counter()-start>180:raise TimeoutError('concurrency probe timeout')
                try:
                    m=watch.memory_info();peak=max(peak,getattr(m,'peak_wset',m.rss))
                except psutil.NoSuchProcess:break
                time.sleep(.005)
            proc.wait(timeout=5)
        finally:
            if proc.poll() is None:proc.kill();proc.wait()
        if proc.returncode:
            err.seek(0);raise RuntimeError(err.read()[-1200:].decode(errors='replace'))
        out.seek(0);raw=out.read();report=json.loads(raw)
    validate(report,mode,source);require(peak>0,'No memory sample');report.update(peak_working_set_bytes=peak,response_sha256=sha(raw));return report


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('binary','base','output','build-source'):p.add_argument('--'+key,type=Path,required=True)
    p.add_argument('--profile',choices=('release','research'),required=True)
    a=p.parse_args();binary=a.binary.resolve();base=a.base.resolve();source=source_snapshot();pin=sha(binary.read_bytes())
    require(not a.output.exists() and sha(base.read_bytes())==BASE_SHA and a.build_source.read_text().strip()==source,'Input binding mismatch')
    modes={}
    for mode in ('f32','int8'):
        modes[mode]=run(binary,base,mode,source);print(mode,json.dumps(modes[mode],separators=(',',':')),flush=True)
    require(modes['f32']['fixture_sha256']==modes['int8']['fixture_sha256'],'Fixture mismatch')
    require(source_snapshot()==source and sha(binary.read_bytes())==pin and sha(base.read_bytes())==BASE_SHA,'Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_performed=False,source_snapshot_sha256=source,base_sha256=BASE_SHA,binary_sha256=pin,binary_bytes=binary.stat().st_size,profile=a.profile,script_sha256=sha(Path(__file__).read_bytes()),host=platform.platform(),logical_cpus=psutil.cpu_count(),modes=modes,total_verified=sum(r['verified'] for m in modes.values() for r in m['rows']),limitations=['Offline semantic encoder and factual relation only; no HTTP, runtime authorization or production serving.','12 repeated authored pairs in four synthetic cache scopes; uncached explicitly bypasses cache; hot prefilled. No cold concurrent insertion or sustained traffic test.','Latency excludes per-request digest verification, throughput includes it and thread creation. One host/run per mode; OS scheduling affects tail latency.','Peak process working set includes setup, cache and all phases. No accuracy or independent qualification claim.'])
    with a.output.open('x',encoding='utf8') as out:json.dump(report,out,indent=2);out.write('\n')
    print('verified',report['total_verified'])


if __name__=='__main__':main()
