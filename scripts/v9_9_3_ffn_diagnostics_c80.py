#!/usr/bin/env python3
"""Validate nested FFN profiles and reproduce rejected AVX2 tile experiments."""
import argparse
import json
import math
import statistics
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_bench_frozen_relations_c76 import BASE_SHA, require, sha

ROOT = Path(__file__).resolve().parents[1]
STAGES = ('ffn_input_ns', 'ffn_gelu_ns', 'ffn_output_ns', 'ffn_residual_ns')
SHAPES = [(768,192),(192,768),(768,256),(256,768),(768,384),(384,768)]


def profile_summary(report, previous):
    require(report['base_sha256']==previous['base_sha256']==BASE_SHA, 'Wrong frozen artifact')
    require(report['input_sha256']==previous['input_sha256'] and report['rounds']==3, 'Wrong inventory or rounds')
    require(report['development_only'] and not report['formal_qualification'] and not report['promotion_eligible'], 'Wrong scope')
    require(set(report['modes'])=={'f32','int8'}, 'Wrong memory modes')
    result={}
    for mode, record in report['modes'].items():
        runs=record['runs']['baseline']; require(len(runs)==3, 'Missing runs')
        gold=previous['modes'][mode]['runs']['candidate'][0]['output_sha256']
        for run in runs:
            p=run['profile']; require(run['output_sha256']==gold and p['encode_calls']==600, 'Output or inventory mismatch')
            require(all(type(p[k]) is int and p[k]>0 for k in STAGES+('ffn_ns',)), 'Invalid nested timings')
            require(sum(p[k] for k in STAGES)<=p['ffn_ns']<=p['bigru_ffn_ns'], 'Overlapping nested timings')
        result[mode]={'fraction_of_ffn':{k:statistics.median(r['profile'][k]/r['profile']['ffn_ns'] for r in runs) for k in STAGES},'p50_us':statistics.median(r['uncached_encode_pair']['p50_us'] for r in runs),'output_sha256':gold}
    return result


def parse_tile(raw):
    lines=raw.strip().splitlines(); require(lines[0]=='parity cases 2640', 'Missing parity verification')
    rows=[]
    for line in lines[1:]:
        r,c,t,before,after=line.split(',');r,c,t=map(int,(r,c,t));before,after=map(float,(before,after))
        require(all(math.isfinite(v) and v>0 for v in (before,after)), 'Invalid latency')
        rows.append(dict(rows=r,cols=c,tokens=t,baseline_us=before,candidate_us=after,speedup=before/after))
    require([(r['rows'],r['cols'],r['tokens']) for r in rows]==[(r,c,t) for r,c in SHAPES for t in (8,16,32,64)], 'Incomplete tile inventory')
    return dict(parity_cases=2640,rows=rows,faster_cases=sum(r['speedup']>1 for r in rows),median_speedup=statistics.median(r['speedup'] for r in rows))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--profile',type=Path,required=True);p.add_argument('--previous',type=Path,required=True);p.add_argument('--output',type=Path,required=True)
    a=p.parse_args();require(not a.output.exists(),'Refuse overwrite')
    raw=a.profile.read_bytes();old=a.previous.read_bytes();summary=profile_summary(json.loads(raw),json.loads(old))
    simd=ROOT/'crates/alr-models/src/simd.rs';fixture=ROOT/'scripts/research/c80_f32_tiles.rs';source=simd.read_bytes();code=fixture.read_bytes()
    with tempfile.TemporaryDirectory(prefix='alr-c80-') as folder:
        rs=Path(folder)/'probe.rs';exe=Path(folder)/'probe.exe';rs.write_bytes(source+b'\n'+code)
        subprocess.run(['rustc','--edition','2021','-C','opt-level=3',str(rs),'-o',str(exe)],check=True,timeout=180)
        report={k:parse_tile(subprocess.check_output([str(exe),k],text=True,timeout=180)) for k in ('2x3','2x4')}
        binary_sha=sha(exe.read_bytes())
    require(simd.read_bytes()==source and fixture.read_bytes()==code and a.profile.read_bytes()==raw and a.previous.read_bytes()==old,'Inputs changed')
    result=dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=BASE_SHA,profile_sha256=sha(raw),previous_sha256=sha(old),simd_sha256=sha(source),fixture_sha256=sha(code),binary_sha256=binary_sha,profile_summary=summary,tiles=report,limitations=['Synthetic matrices, standalone optimized rustc on AVX2/FMA; not production or frozen-model performance.','Six alternating measurements per shape, 40 iterations each; scheduling and concurrent host load are not controlled.','No approximate GELU, no kernel promotion.'])
    with a.output.open('x',encoding='utf8') as out:json.dump(result,out,indent=2);out.write('\n')
    print(json.dumps({'profile':summary,'tiles':{k:{x:v[x] for x in ('parity_cases','faster_cases','median_speedup')} for k,v in report.items()}},indent=2))


if __name__=='__main__':main()
