#!/usr/bin/env python3
"""Isolated, minimal release REST benchmark; authored fixtures, no model or gate.

Measures warm repeated requests, HTTP loopback latency and process working set.
Run only after rebuilding the release binary from the recorded source snapshot.
"""
import argparse
import hashlib
import http.client
import json
import math
import os
import platform
import socket
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import psutil
from v8_7_release_bench import CHOICE_CRITERIA, CONTRADICTION, RUBRIC
from v9_9_3_build_evidence import source_snapshot


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def percentile(values, p):
    return sorted(values)[max(0, math.ceil(p * len(values)) - 1)] if values else None


def request(conn, path, body, key):
    raw = json.dumps(body).encode() if body is not None else None
    start = time.perf_counter_ns()
    conn.request('POST' if raw is not None else 'GET', path, raw, {'Authorization': 'Bearer ' + key, 'Content-Type': 'application/json'})
    response = conn.getresponse()
    data = response.read()
    elapsed = (time.perf_counter_ns() - start) / 1e6
    result = json.loads(data)
    if response.status != 200 or not isinstance(result, dict) or result.get('action_authorized') is True or result.get('error'):
        raise RuntimeError(f'Unexpected response {response.status}: {str(result)[:160]}')
    return elapsed


def measure(port, key, workload, concurrency, total):
    path, body = workload
    def worker(count):
        latencies, errors = [], []
        conn = http.client.HTTPConnection('127.0.0.1', port, timeout=10)
        try:
            for _ in range(count):
                try:
                    latencies.append(request(conn, path, body, key))
                except (OSError, ValueError, RuntimeError, http.client.HTTPException) as exc:
                    errors.append(str(exc)[:160]); conn.close()
        finally:
            conn.close()
        return latencies, errors
    start = time.perf_counter()
    with ThreadPoolExecutor(max_workers=concurrency) as pool:
        parts = list(pool.map(worker, [total // concurrency + (i < total % concurrency) for i in range(concurrency)]))
    seconds = time.perf_counter() - start
    timings = [v for a, _ in parts for v in a]; errors = [e for _, b in parts for e in b]
    return dict(concurrency=concurrency, requests=total, successful=len(timings), errors=len(errors), error_examples=errors[:3], elapsed_s=seconds, successful_rps=len(timings)/seconds, p50_ms=percentile(timings,.5), p95_ms=percentile(timings,.95), p99_ms=percentile(timings,.99))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary', type=Path, required=True); p.add_argument('--output', type=Path, required=True)
    args = p.parse_args(); binary = args.binary.resolve(); pin = sha(binary); source = source_snapshot()
    if args.output.exists(): raise ValueError('Refuse overwrite')
    workloads = {'choice': ('/v1/dynamic/choice', {'state':'i was charged twice for the same order','criteria':CHOICE_CRITERIA}), 'noul': ('/v1/dynamic/noul', {'state':CONTRADICTION,'proposition':'was the address wrong?'}), 'score': ('/v1/dynamic/score', {'state':'total outage, all customers blocked, financial loss','criteria':RUBRIC})}
    with tempfile.TemporaryDirectory(prefix='alr-c75-') as directory:
        root = Path(directory); key = 'c75-isolated-fixture-reader-12345'
        principals = root/'principals.json'; principals.write_text(json.dumps([{'actor':'reader','tenant':'default','api_key':key,'permissions':['infer']}]), encoding='utf8')
        # Never inherit deployment-specific ALR config, credentials or data.
        env = {k:v for k,v in os.environ.items() if not k.upper().startswith('ALR_')}
        env.update(ALR_BIND_HOST='127.0.0.1',ALR_DATA_DIR=str(root/'data'),ALR_PRINCIPALS=str(principals),ALR_TENANT='default',ALR_CALIBRATION='off',ALR_CASCADE='on',ALR_LEARNING='off',ALR_TEACHER='off',ALR_LOG_LEVEL='error',ALR_MAX_CONCURRENT_REQUESTS='64',ALR_REQUEST_TIMEOUT_MS='10000')
        with socket.socket() as sock:
            sock.bind(('127.0.0.1',0)); port = sock.getsockname()[1]
        env['ALR_PORT']=str(port)
        with (root/'serve.log').open('w+b') as log:
            start=time.perf_counter(); proc=subprocess.Popen([str(binary),'serve'],env=env,cwd=root,stdout=log,stderr=subprocess.STDOUT)
            try:
                watch=psutil.Process(proc.pid)
                while True:
                    if proc.poll() is not None or time.perf_counter()-start>30:
                        log.seek(0); raise RuntimeError('Startup failed: '+log.read()[-1200:].decode(errors='replace'))
                    conn=http.client.HTTPConnection('127.0.0.1',port,timeout=1)
                    try:
                        request(conn,'/health',None,key); break
                    except (OSError,ValueError,RuntimeError,http.client.HTTPException): time.sleep(.05)
                    finally: conn.close()
                startup_ms=(time.perf_counter()-start)*1000
                # Confirm that the selected port is owned by our child process.
                if not any(c.laddr.port==port and c.status==psutil.CONN_LISTEN for c in watch.net_connections(kind='tcp')):
                    raise RuntimeError('Listening socket ownership not verified')
                idle=watch.memory_info().rss; results=[]
                for name,workload in workloads.items():
                    warm=measure(port,key,workload,1,50)
                    if warm['errors']: raise RuntimeError(f'Warmup failed: {warm}')
                    for concurrency in (1,8,32):
                        row=measure(port,key,workload,concurrency,320); row.update(workload=name,rss_bytes=watch.memory_info().rss)
                        results.append(row); print(json.dumps(row),flush=True)
                memory=watch.memory_info(); peak=getattr(memory,'peak_wset',None)
            finally:
                if proc.poll() is None: proc.terminate()
                try: proc.wait(timeout=5)
                except subprocess.TimeoutExpired: proc.kill(); proc.wait()
    if sha(binary)!=pin or source_snapshot()!=source: raise RuntimeError('Benchmark inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,binary_sha256=pin,binary_bytes=binary.stat().st_size,source_snapshot_sha256=source,benchmark_sha256=sha(Path(__file__)),host=platform.platform(),logical_cpus=os.cpu_count(),startup_ms=startup_ms,idle_rss_bytes=idle,peak_working_set_bytes=peak,rows=results,total_requests=sum(r['requests'] for r in results),total_errors=sum(r['errors'] for r in results),limitations=['Minimal release server; no learned artifact loaded.','Repeated authored requests, warmed caches, loopback HTTP; not model accuracy, cold inference, production traffic or server-only timing.','RSS is process working set sampled between phases; Windows peak working set includes startup.','Single host, uncontrolled concurrent host load. No sealed qualification data.'])
    with args.output.open('x',encoding='utf8') as f: json.dump(report,f,indent=2); f.write('\n')
    print('total',report['total_requests'],'errors',report['total_errors'],'idle',idle,'peak',peak,flush=True)
    if report['total_errors']: raise SystemExit(1)


if __name__=='__main__': main()
