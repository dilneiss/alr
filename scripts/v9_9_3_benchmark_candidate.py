#!/usr/bin/env python3
"""Candidate-bound CPU research benchmark, using the actual Decisions CLI.

Compare the same registered development requests in alternating candidate
order. Measure cold process wall time, engine-reported batch time and sampled
OS peak working set separately. No promotion or production authorization.
"""
import argparse
import hashlib
import json
import math
import platform
import subprocess
import tempfile
import time
from pathlib import Path

import psutil

from v9_9_2_eval_decisions import MANIFESTS, load_inventory
from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_decisions_research import research_binding


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def percentile(values, p):
    if not values or not 0 <= p <= 1 or any(not math.isfinite(x) or x < 0 for x in values):
        raise ValueError('Invalid sample')
    return sorted(values)[max(0, math.ceil(p*len(values))-1)]


def summarize(rows):
    result={'requests':len(rows),'questions':sum(r['questions'] for r in rows)}
    for key in ('wall_ms','engine_ms','peak_working_set_bytes'):
        values=[r[key] for r in rows if r[key] is not None]
        result[key]={'samples':len(values),'p50':percentile(values,.5),'p95':percentile(values,.95),'max':max(values)} if values else {'samples':0}
    return result


def measure(binary,candidate,candidate_sha,scenario):
    with tempfile.TemporaryFile() as out,tempfile.TemporaryFile() as err:
        start=time.perf_counter()
        proc=subprocess.Popen([str(binary),'decisions','--input',str(scenario['path']),'--research-artifact',str(candidate)],stdout=out,stderr=err)
        peak=None
        try:
            try: watcher=psutil.Process(proc.pid)
            except psutil.NoSuchProcess: watcher=None
            while proc.poll() is None:
                if time.perf_counter()-start>180:raise TimeoutError('CLI request timeout')
                if watcher is not None:
                    try:
                        m=watcher.memory_info();current=getattr(m,'peak_wset',m.rss);peak=max(peak or 0,current)
                    except (psutil.NoSuchProcess,psutil.AccessDenied): watcher=None
                time.sleep(.005)
            elapsed=(time.perf_counter()-start)*1000
        finally:
            if proc.poll() is None:proc.kill();proc.wait()
        if proc.returncode:
            err.seek(0);raise RuntimeError(err.read()[-800:].decode('utf8',errors='replace'))
        out.seek(0);response=json.load(out)
    ok,reasons=research_binding(response,candidate_sha,scenario['questions'])
    if not ok:raise ValueError('Candidate binding failure: '+str(reasons))
    stats=response['batch_stats'];count=len(scenario['questions'])
    if stats['question_count']!=count:raise ValueError('Question count mismatch')
    return {'scenario_id':scenario['id'],'request_sha256':sha(Path(scenario['path'])),'questions':count,'wall_ms':elapsed,'engine_ms':stats['total_latency_us']/1000,'peak_working_set_bytes':peak,'profile':stats['profile'],'answer_signature':hashlib.sha256(json.dumps({k:{field:v.get(field) for field in ('answer','state','status','probabilities','citations','contradicting_citations')} for k,v in response['answers'].items()},sort_keys=True,ensure_ascii=False).encode()).hexdigest()}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('base','candidate','binary','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={'base':a.base.resolve(),'candidate':a.candidate.resolve()};binary=a.binary.resolve();hashes={k:sha(v) for k,v in paths.items()};binary_sha=sha(binary);source=source_snapshot()
    inventory=load_inventory('regression',MANIFESTS['regression']);request_hashes={r['id']:sha(Path(r['path'])) for r in inventory}
    rows={k:[] for k in paths}
    for i,scenario in enumerate(inventory):
        order=('base','candidate') if i%2==0 else ('candidate','base')
        for k in order:rows[k].append(measure(binary,paths[k],hashes[k],scenario))
        if (i+1)%10==0:print('paired requests',i+1,'of',len(inventory),flush=True)
    if any(sha(v)!=hashes[k] for k,v in paths.items()) or sha(binary)!=binary_sha or source_snapshot()!=source or any(sha(Path(r['path']))!=request_hashes[r['id']] for r in inventory):raise ValueError('Inputs changed during benchmark')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,candidate_sha256=hashes,artifact_bytes={k:v.stat().st_size for k,v in paths.items()},binary_sha256=binary_sha,binary_bytes=binary.stat().st_size,source_snapshot_sha256=source,platform=platform.platform(),logical_cpus=psutil.cpu_count(),physical_cpus=psutil.cpu_count(logical=False),summary={k:summarize(v) for k,v in rows.items()},observations=rows,limitations=['Single sequential request per scenario per model; no concurrent load, HTTP transport, or sustained warm-cache test.','Engine time is reported by evaluate_decisions; wall time includes process launch, artifact decode, research re-encoding and output. Polling adds up to approximately one polling interval.','Windows peak working set is sampled while the process is alive; an unsampled later peak may be missed. This is CLI process memory, not minimal server RSS.','No independent qualification or calibration. Both models are loaded through the read-only research CLI.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(report['summary'],indent=2))


if __name__=='__main__':main()
