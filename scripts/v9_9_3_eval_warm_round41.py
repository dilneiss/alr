#!/usr/bin/env python3
"""Paired native warm-inference diagnostic; not a qualification or JEV result."""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import math
import subprocess
import tempfile
import time
from pathlib import Path

import psutil

from v9_9_3_eval_relational_dimensions_round41 import inventory


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def requests():
    rows = []
    for item in inventory():
        request = item['request']
        primitive = next(iter(request['questions'].values()))['type']
        rows.append(dict(id=item['id'], primitive=primitive, request=request))
    for subject, proposition, observation in (
        ('Radio 812', 'The radio is operational', 'The radio is operational.'),
        ('Gate 237', 'The gate is open', 'The gate is not open.'),
        ('Pump 481', 'The pump is active', 'The pump might be active.'),
        ('Tank 296', 'The tank is full', 'The tank has a red label.'),
    ):
        req = copy.deepcopy(rows[0]['request'])
        key = subject.lower().replace(' ', '-')
        req['subject'] = dict(id=key, type='equipment', name=subject)
        req['decisionPrompt'] = 'Determine whether the proposition is established.'
        req['questions'] = {'noul': {'type': 'noul', 'proposition': proposition}}
        fact = req['evidence'][0]
        fact.update(id='obs', subject_id=key, excerpt=observation)
        req['evidence'] = [fact]
        rows.append(dict(id=key, primitive='noul', request=req))
    # Benchmark only: no reference labels or registered evaluation data.
    return rows


def execute(binary, artifact, corpus, warmup, passes):
    peak_sample = 0
    peak_os = 0
    started = time.perf_counter()
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        process = subprocess.Popen([str(binary), str(artifact), str(corpus),
                                    str(warmup), str(passes)], stdout=out, stderr=err)
        try:
            monitor = psutil.Process(process.pid)
            while process.poll() is None:
                try:
                    mem = monitor.memory_info()
                    peak_sample = max(peak_sample, mem.rss)
                    peak_os = max(peak_os, getattr(mem, 'peak_wset', 0))
                except (psutil.NoSuchProcess, psutil.AccessDenied):
                    pass
                if time.perf_counter() - started > 600:
                    raise TimeoutError('native benchmark exceeded ten minutes')
                time.sleep(0.01)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        if process.returncode != 0:
            err.seek(0)
            raise RuntimeError(err.read().decode('utf-8', errors='replace'))
        out.seek(0)
        result = json.load(out)
    assert result['candidate_sha256'] == sha(artifact)
    assert result['request_sha256'] == sha(corpus)
    assert not result['debug_assertions'] and not result['action_authorized']
    assert result['warmup_passes'] == warmup and result['measured_passes'] == passes
    expected = {r['id']: r['primitive'] for r in json.loads(corpus.read_bytes())}
    assert {r['id']: r['primitive'] for r in result['cases']} == expected
    assert all(len(r['latency_ns']) == passes and min(r['latency_ns']) > 0
               for r in result['cases'])
    result.update(executable_sha256=sha(binary), executable_bytes=binary.stat().st_size,
                  sampled_peak_rss_bytes=peak_sample or None,
                  os_peak_working_set_bytes=peak_os or None)
    return result


def stats(samples):
    xs = sorted(samples)
    return dict(n=len(xs), **{f'p{p}_ms': xs[math.ceil(len(xs)*p/100)-1]/1e6
                              for p in (50, 95, 99)},
                native_requests_per_second=len(xs)*1e9/sum(xs))


def summarize(runs):
    grouped = {'all': []}
    answer_hashes = {}
    for run in runs:
        for case in run['cases']:
            previous = answer_hashes.setdefault(case['id'], case['answer_sha256'])
            assert previous == case['answer_sha256'], 'unstable output across runs'
            grouped['all'].extend(case['latency_ns'])
            grouped.setdefault(case['primitive'], []).extend(case['latency_ns'])
    return dict(latency={key: stats(value) for key, value in grouped.items()},
                measured_loop_requests_per_second=sum(len(r['cases'])*r['measured_passes'] for r in runs)*1e9/sum(r['measured_wall_ns'] for r in runs),
                sampled_peak_rss_bytes=max(r['sampled_peak_rss_bytes'] or 0 for r in runs) or None,
                os_peak_working_set_bytes=max(r['os_peak_working_set_bytes'] or 0 for r in runs) or None,
                executable_bytes=runs[0]['executable_bytes'],
                answer_hashes=answer_hashes)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('before', 'after', 'artifact', 'output'):
        p.add_argument('--'+name, required=True, type=Path)
    p.add_argument('--warmup', type=int, default=5)
    p.add_argument('--passes', type=int, default=20)
    a = p.parse_args()
    binaries = {'before': a.before.resolve(), 'after': a.after.resolve()}
    identities = {k: sha(v) for k, v in binaries.items()}
    if identities['before'] == identities['after']:
        p.error('Distinct executable identities are required for a cross-runtime comparison')
    if a.output.exists():
        p.error('Output must be new')
    corpus = a.output.with_suffix('.requests.json')
    with corpus.open('x', encoding='utf-8', newline='\n') as f:
        json.dump(requests(), f, ensure_ascii=False, sort_keys=True)
    runs = {key: [] for key in binaries}
    for key in ('before', 'after', 'after', 'before'):
        runs[key].append(execute(binaries[key], a.artifact.resolve(), corpus.resolve(), a.warmup, a.passes))
        if runs[key][-1]['executable_sha256'] != identities[key]:
            raise RuntimeError('Executable identity changed during paired measurement')
    summary = {k: summarize(v) for k, v in runs.items()}
    changed = [key for key, val in summary['before']['answer_hashes'].items()
               if val != summary['after']['answer_hashes'][key]]
    report = dict(development_only=True, formal_qualification=False,
                  measurement='native warm cached requests; sequential ABBA; no network or CLI startup',
                  rss_scope='sampled process RSS and OS peak working set when available, including model load',
                  candidate_sha256=sha(a.artifact), request_sha256=sha(corpus),
                  harness_sha256=sha(Path(__file__)), runs=runs, summary=summary,
                  changed_answer_hashes=changed)
    with a.output.open('x', encoding='utf-8', newline='\n') as f:
        json.dump(report, f, indent=2, allow_nan=False)
        f.write('\n')
    print(json.dumps({k: {n: v for n, v in s.items() if n != 'answer_hashes'}
                      for k, s in summary.items()}, indent=2))
    print('Changed answer hashes:', len(changed))


if __name__ == '__main__':
    main()
