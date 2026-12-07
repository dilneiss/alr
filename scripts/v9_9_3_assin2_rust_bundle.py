"""Pack pinned research assets and measure native raw-text inference.

No training, model selection, protected evaluation data or promotion.
"""
import argparse
import json
import math
import platform
import struct
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


SECTION_LIMITS = (1024, 2 * 1024 * 1024, 4 * 1024 * 1024, 65536)
PROBABILITY_FIELDS = ('structural_probability', 'lexical_probability')


def pack(parts):
    if len(parts) != len(SECTION_LIMITS) or any(
        not isinstance(p, bytes) or not 0 < len(p) <= limit
        for p, limit in zip(parts, SECTION_LIMITS)
    ):
        raise ValueError('invalid bundle section inventory')
    return b'ALRREL01'+b''.join(struct.pack('<I',len(p))+bytes.fromhex(sha(p)) for p in parts)+b''.join(parts)


def replay(args, payload):
    result=subprocess.run(args,input=payload,text=True,encoding='utf8',capture_output=True,check=True,timeout=180)
    return [json.loads(line) for line in result.stdout.splitlines()]


def prediction_error(reference, actual, count):
    if len(reference) != count or len(actual) != count or count <= 0:
        raise ValueError('missing predictions')
    error = 0.0
    for a, b in zip(reference, actual):
        for row in (a, b):
            if not isinstance(row, dict) or 'decision' not in row:
                raise ValueError('invalid prediction record')
            decision = row['decision']
            if decision is not None and (type(decision) is not int or decision not in (0, 1)):
                raise ValueError('invalid decision')
            for key in PROBABILITY_FIELDS:
                value = row.get(key)
                if type(value) not in (int, float) or not math.isfinite(value) or not 0 <= value <= 1:
                    raise ValueError('invalid probability')
        if a['decision'] != b['decision']:
            raise ValueError('decision parity failure')
        error = max(error, *(abs(a[k]-b[k]) for k in PROBABILITY_FIELDS))
    if error > 1e-12:
        raise ValueError('probability parity failure')
    return error


def validate_benchmark(records, rows):
    if len(records) != 1 or not isinstance(records[0], dict):
        raise ValueError('invalid benchmark inventory')
    result = records[0]
    fields = ('rows', 'iterations', 'load_ns', 'elapsed_ns', 'p50_ns', 'p95_ns', 'p99_ns')
    if any(type(result.get(k)) is not int or result[k] <= 0 for k in fields):
        raise ValueError('invalid benchmark timing')
    if result['rows'] != rows or result['iterations'] != rows * 10:
        raise ValueError('invalid benchmark support')
    if not result['p50_ns'] <= result['p95_ns'] <= result['p99_ns'] <= result['elapsed_ns']:
        raise ValueError('invalid benchmark quantiles')
    rate = result.get('throughput_per_second')
    if type(rate) not in (int, float) or not math.isfinite(rate) or rate <= 0:
        raise ValueError('invalid benchmark throughput')
    if not math.isclose(rate, result['iterations'] * 1e9 / result['elapsed_ns'], rel_tol=1e-12):
        raise ValueError('benchmark throughput mismatch')
    return result


def run(binary, reference, output):
    audit=ROOT/'data/audit/v9/v9.9.3'
    files=[audit/f'assin2-{n}-v1.json' for n in ('rust-head-parity','rust-lexical-parity','rust-raw-parity','quantization')]
    snapshots={p:p.read_bytes() for p in files}
    heads,lexical,raw,quant=(json.loads(snapshots[p]) for p in files)
    verified=verify(ROOT)
    if raw['prior_report_sha256']!=sha(snapshots[files[1]]) or heads['quantization_report_sha256']!=sha(snapshots[files[3]]) or quant['source_manifest_sha256']!=verified['manifest_sha256']:
        raise ValueError('report identity mismatch')
    pins={binary:sha(binary.read_bytes()), reference:sha(reference.read_bytes())}
    if pins[reference]!=raw['binary_sha256']:
        raise ValueError('reference executable mismatch')
    vocab=ROOT/'target/assin2-rust-lexical-v1/vocabulary.alrtfi'
    config=ROOT/'target/assin2-rust-relation-v1/config.json'
    output.mkdir(parents=True)
    results={}
    for bits in (8,16):
        name=f'int{bits}'
        paths=[ROOT/f'target/assin2-rust-head-v1-final/{head}-{name}.alrqcf' for head in ('structural_pair','lexical_pair')]+[vocab,config]
        expected=[heads['variants'][name]['artifacts'][head] for head in ('structural_pair','lexical_pair')]+[lexical['vocabulary_sha256'],lexical['config_sha256']]
        parts=[]; ref_args=[str(reference.resolve())]
        for path,digest in zip(paths,expected):
            content=path.read_bytes();pins[path]=sha(content)
            if pins[path]!=digest: raise ValueError('asset mismatch')
            parts.append(content);ref_args.extend([str(path.resolve()),digest])
        ref_args.append('--raw')
        bundle=output/f'relation-{name}.alrrel'; content=pack(parts)
        with bundle.open('xb') as stream: stream.write(content)
        pins[bundle]=sha(content)
        args=[str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        results[name]=dict(bundle_bytes=len(content),bundle_sha256=pins[bundle],envelope_bytes=len(content)-sum(map(len,parts)),roles={})
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            data=path.read_bytes();pins[path]=sha(data)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition drift')
            rows=[json.loads(line) for line in data.splitlines() if line.strip()]
            payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            prior=replay(ref_args,payload);actual=replay(args,payload)
            error=prediction_error(prior,actual,len(rows))
            metrics=summarize(labels(rows),[r['decision'] for r in actual])
            if metrics!=raw['variants'][name][role]['metrics']: raise ValueError('metric mismatch')
            results[name]['roles'][role]=dict(rows=len(rows),changed_decisions=0,max_probability_error=error,metrics=metrics)
            if role=='validation':
                bench=replay(args+['--bench'],payload)
                results[name]['benchmark']=validate_benchmark(bench,len(rows))
        # Test outer digest mismatch without modifying the pinned bundle.
        invalid=subprocess.run([*args[:-1],'0'*64],input='',text=True,capture_output=True,timeout=30)
        if invalid.returncode==0: raise ValueError('wrong digest accepted')
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                host=platform.platform(),processor=platform.processor(),binary_sha256=pins[binary],reference_sha256=pins[reference],binary_bytes=binary.stat().st_size,
                prior_report_sha256=sha(snapshots[files[2]]),script_sha256=sha(Path(__file__).read_bytes()),variants=results,
                benchmark_scope='single thread, one warmup pass, ten measured passes, native predict only; excludes JSON and process startup; no RSS measurement')


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','output','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    result=run(args.binary,args.reference,args.output)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(result,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps(result))
