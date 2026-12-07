#!/usr/bin/env python3
"""Read-only GELU saturation study; aggregate distribution and synthetic timings."""
import argparse
import json
import math
import re
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_bench_frozen_relations_c76 import BASE_SHA, require, sha
from v9_9_3_build_evidence import source_snapshot

ROOT = Path(__file__).resolve().parents[1]
MIXES = (0, 1, 10, 100, 500, 1000)
PARITY_CASES = 2 * (0x41000000 - 0x40a00000 + 1) + 1_000_000 + 9


def summarize(report, previous):
    require(report['base_sha256'] == previous['base_sha256'] == BASE_SHA, 'Wrong frozen artifact')
    require(report['input_sha256'] == previous['input_sha256'] and report['rounds'] == 1, 'Wrong input inventory')
    require(report['development_only'] and not report['formal_qualification'] and not report['promotion_eligible'], 'Wrong scope')
    require(set(report['modes']) == set(previous['modes']) == {'f32', 'int8'}, 'Wrong modes')
    result = {}
    for mode, record in report['modes'].items():
        runs = record['runs']['baseline']; require(len(runs) == 1, 'Wrong run count')
        run = runs[0]; p = run['profile']; d = p['gelu_distribution']; gold = previous['modes'][mode]['runs']['baseline'][0]['output_sha256']
        require(run['output_sha256'] == gold and p['encode_calls'] == 600, 'Output or inventory mismatch')
        bins = d['magnitude']; counts = [d[k] for k in ('total','nonfinite','negative_saturated','positive_saturated','saturation_mismatches')]
        require(len(bins) == 10 and all(type(v) is int and v >= 0 for v in bins + counts), 'Invalid distribution')
        require(d['total'] > 0 and sum(bins) + d['nonfinite'] == d['total'], 'Incomplete distribution')
        sat = d['negative_saturated'] + d['positive_saturated']
        require(sat == sum(bins[7:]) and d['saturation_mismatches'] <= sat, 'Inconsistent saturation counts')
        require(d['nonfinite'] == 0 and d['saturation_mismatches'] == 0, 'Nonfinite activations or nonexact shortcut')
        result[mode] = dict(distribution=d, saturation_fraction=sat/d['total'], output_sha256=gold)
    require(result['f32']['distribution']['total'] == result['int8']['distribution']['total'], 'Mode activation inventory differs')
    return result


def parse_micro(raw):
    lines = raw.strip().splitlines(); require(lines and lines[0] == f'parity,{PARITY_CASES}', 'Incomplete parity checks')
    rows = []
    for line in lines[1:]:
        mix, before, after = line.split(','); mix = int(mix); before, after = float(before), float(after)
        require(all(math.isfinite(v) and v > 0 for v in (before, after)), 'Invalid timings')
        rows.append(dict(saturation_permille=mix, baseline_ns=before, candidate_ns=after, speedup=before/after))
    require(tuple(r['saturation_permille'] for r in rows) == MIXES, 'Incomplete timing inventory')
    return dict(parity_cases=PARITY_CASES, rows=rows)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for key in ('profile','previous','output'): p.add_argument('--'+key,type=Path,required=True)
    a = p.parse_args(); require(not a.output.exists(), 'Refuse overwrite')
    source = source_snapshot(); raw = a.profile.read_bytes(); old = a.previous.read_bytes(); report = json.loads(raw)
    require(report['source_snapshot_sha256'] == source, 'Stale profile source')
    distribution = summarize(report, json.loads(old))
    rust = ROOT/'crates/alr-models/src/semantic_v95.rs'; fixture = ROOT/'scripts/research/c81_gelu_saturation.rs'
    rust_bytes = rust.read_bytes(); fixture_bytes = fixture.read_bytes()
    code = rust_bytes.decode('utf8')
    # Use exact reference and candidate source, rather than a divergent copy.
    funcs = []
    for name in ('gelu_tanh','gelu_saturation_c81'):
        m = re.search(r'^fn '+name+r'\(x: f32\) -> f32 \{.*?^\}', code, re.M|re.S)
        require(m is not None, 'Missing GELU implementation'); funcs.append('#[inline]\n'+m.group())
    with tempfile.TemporaryDirectory(prefix='alr-c81-') as folder:
        rs = Path(folder)/'probe.rs'; exe = Path(folder)/'probe.exe'
        rs.write_bytes(('\n'.join(funcs)+'\n').encode()+fixture_bytes)
        subprocess.run(['rustc','--edition','2021','-C','opt-level=3',str(rs),'-o',str(exe)],check=True,timeout=180)
        binary_sha = sha(exe.read_bytes())
        micro = parse_micro(subprocess.check_output([str(exe)],text=True,timeout=180))
    require(source_snapshot() == source and rust.read_bytes() == rust_bytes and fixture.read_bytes() == fixture_bytes and a.profile.read_bytes() == raw and a.previous.read_bytes() == old, 'Inputs changed')
    result = dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=BASE_SHA,source_snapshot_sha256=source,profile_sha256=sha(raw),previous_sha256=sha(old),fixture_sha256=sha(fixture_bytes),binary_sha256=binary_sha,distribution=distribution,microbenchmark=micro,limitations=['Aggregate FFN inputs from 600 encodes per memory mode on fixed development pairs, not production activation distribution.','Standalone synthetic mixes, seven alternating batches per mix; no actual activation values retained.','Nonfinite parity permits NaN payload differences; finite outputs including signed zero compared bitwise.','Distribution collection overhead is not a latency measurement. Candidate remains research only.'])
    with a.output.open('x',encoding='utf8') as out: json.dump(result,out,indent=2);out.write('\n')
    print(json.dumps({'distribution':distribution,'microbenchmark':micro},indent=2))


if __name__=='__main__':main()
