"""Compare four execution modes on identical frozen compact bundles in release."""
import argparse
import json
import os
import platform
import re
import statistics
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_parallel_benchmark import measured_process
from v9_9_3_assin2_pool_replay import run as replay_pool
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import same_number, strict_json

ROUNDS = 3
ROWS = 550
CONFIGS = (('scalar', 1, 1),) + tuple(
    (mode, size, workers) for size in (64, 256)
    for mode, workers in (('scalar', 1), ('sequential', 1), ('scoped', 4),
                          ('pool', 4), ('scoped', 16), ('pool', 16)))
FIELDS = ('load_ns', 'setup_ns', 'batch_p50_ns', 'batch_p95_ns', 'batch_p99_ns', 'throughput_per_second')


def key(config):
    return '-'.join(map(str, config))


def validate_capture(capture, config):
    mode, size, workers = config
    timing, memory = capture['timing'], capture['memory']
    expected = dict(mode=mode, batch_size=size, workers=workers, rows=ROWS,
                    iterations=ROWS*10, exact_predictions=ROWS*10, batches=((ROWS+size-1)//size)*10)
    for field, value in expected.items():
        if type(timing.get(field)) is not type(value) or timing[field] != value:
            raise ValueError('invalid benchmark inventory: '+field)
    for field in ('load_ns','setup_ns','elapsed_ns','batch_p50_ns','batch_p95_ns','batch_p99_ns'):
        if type(timing.get(field)) is not int or timing[field] < (0 if field=='setup_ns' else 1):
            raise ValueError('invalid timing: '+field)
    if not timing['batch_p50_ns'] <= timing['batch_p95_ns'] <= timing['batch_p99_ns'] <= timing['elapsed_ns']:
        raise ValueError('invalid latency quantiles')
    if not same_number(timing.get('throughput_per_second'),ROWS*10*1e9/timing['elapsed_ns']):
        raise ValueError('invalid throughput')
    for field in ('rss_samples','sampled_peak_rss_bytes'):
        if type(memory.get(field)) is not int or memory[field]<=0: raise ValueError('invalid RSS')
    peak=memory.get('sampled_windows_peak_working_set_bytes')
    if peak is not None and (type(peak) is not int or peak<memory['sampled_peak_rss_bytes']): raise ValueError('invalid peak working set')
    return timing


def summarize(runs, config):
    if len(runs)!=ROUNDS: raise ValueError('round count mismatch')
    for r in runs: validate_capture(r,config)
    return {**{f:statistics.median(r['timing'][f] for r in runs) for f in FIELDS},
            'max_sampled_rss_bytes':max(r['memory']['sampled_peak_rss_bytes'] for r in runs)}


def verify_report(raw, prior_raw):
    report, prior = strict_json(raw), strict_json(prior_raw)
    expected = dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                    reused_validation=True,profile='compact',rounds=ROUNDS,configurations=[list(c) for c in CONFIGS],
                    decision_comparisons=81810,probability_comparisons=163620,rejected_controls=78)
    for field,value in expected.items():
        if type(report.get(field)) is not type(value) or report[field]!=value: raise ValueError('invalid report field: '+field)
    for field in ('binary_sha256','reference_sha256','script_sha256','prior_report_sha256'):
        if not isinstance(report.get(field),str) or not re.fullmatch(r'[0-9a-f]{64}',report[field]): raise ValueError('invalid digest')
    if report['prior_report_sha256']!=sha(prior_raw) or report['reference_sha256']!=prior['reference_sha256'] or report['binary_sha256'] in (prior['reference_sha256'],prior['binary_sha256']):
        raise ValueError('provenance mismatch')
    if type(report.get('binary_bytes')) is not int or report['binary_bytes']<=0: raise ValueError('invalid executable size')
    if set(report['variants'])!={'int8','int16'}: raise ValueError('width inventory mismatch')
    count=predictions=0
    for width,variant in report['variants'].items():
        if variant['bundle_sha256']!=prior['variants'][width]['bundle_sha256']: raise ValueError('bundle identity mismatch')
        if variant['parity']!=prior['variants'][width]: raise ValueError('release parity evidence mismatch')
        for field in ('runs','medians'):
            if set(variant[field])!={key(c) for c in CONFIGS}: raise ValueError('configuration inventory mismatch')
        for c in CONFIGS:
            k=key(c); runs=variant['runs'][k]; actual=variant['medians'][k]; expected=summarize(runs,c)
            if set(actual)!=set(expected) or any(not same_number(actual[f],v) for f,v in expected.items()): raise ValueError('summary mismatch')
            count+=len(runs);predictions+=sum(r['timing']['exact_predictions'] for r in runs)
    if count!=78 or predictions!=429000: raise ValueError('total inventory mismatch')
    return dict(report_sha256=sha(raw),runs=count,exact_predictions=predictions,verified_summary=True,formal_qualification=False)


def run(binary, reference):
    import psutil
    audit=ROOT/'data/audit/v9/v9.9.3'
    prior_path=audit/'assin2-pool-replay-v1.json'; quant_path=audit/'assin2-quantization-v1.json'
    snapshots={p:p.read_bytes() for p in (prior_path,quant_path)}; prior,quant=(json.loads(snapshots[p]) for p in (prior_path,quant_path))
    inventory=verify(ROOT)
    if inventory['manifest_sha256']!=quant['source_manifest_sha256']: raise ValueError('development inventory mismatch')
    pins={binary:sha(binary.read_bytes()),reference:sha(reference.read_bytes())}
    if pins[reference]!=prior['reference_sha256'] or pins[binary] in (pins[reference],prior['binary_sha256']): raise ValueError('binary mismatch')
    parity=replay_pool(binary,reference)
    if parity['variants']!=prior['variants']: raise ValueError('release parity differs from debug evidence')
    source=ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl'; raw=source.read_bytes(); pins[source]=sha(raw)
    if pins[source]!=quant['partition_sha256']['validation']: raise ValueError('partition drift')
    rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
    if len(rows)!=ROWS: raise ValueError('row inventory mismatch')
    payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
    variants={}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';pins[bundle]=sha(bundle.read_bytes())
        if pins[bundle]!=prior['variants'][width]['bundle_sha256']: raise ValueError('bundle mismatch')
        args=[str(binary.resolve()),str(bundle.resolve()),pins[bundle]];runs={key(c):[] for c in CONFIGS}
        for r in range(ROUNDS):
            order=CONFIGS if r%2==0 else tuple(reversed(CONFIGS))
            shift=(r*4)%len(order);order=order[shift:]+order[:shift]
            for config in order:
                records,memory=measured_process(args+['--bench-batch',*map(str,config),'--profile','compact'],payload)
                if len(records)!=1: raise ValueError('unexpected benchmark output')
                capture=dict(timing=records[0],memory=memory);validate_capture(capture,config);runs[key(config)].append(capture)
        variants[width]=dict(bundle_sha256=pins[bundle],parity=parity['variants'][width],runs=runs,medians={key(c):summarize(runs[key(c)],c) for c in CONFIGS})
    if verify(ROOT)!=inventory or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                profile='compact',rounds=ROUNDS,configurations=CONFIGS,binary_sha256=pins[binary],binary_bytes=binary.stat().st_size,reference_sha256=pins[reference],
                prior_report_sha256=sha(snapshots[prior_path]),script_sha256=sha(Path(__file__).read_bytes()),host=platform.platform(),logical_cpus=os.cpu_count(),physical_cpus=psutil.cpu_count(logical=False),
                decision_comparisons=parity['decision_comparisons'],probability_comparisons=parity['probability_comparisons'],rejected_controls=parity['rejected_controls'],
                scope='same release binary; compact profile; one warmup pass and ten timed passes; chunk latency, not per-row; setup and load excluded from throughput; sampled whole-process RSS',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out','verify-report','prior'): parser.add_argument('--'+name,type=Path)
    args=parser.parse_args()
    if args.verify_report is not None:
        if args.prior is None or any(p is not None for p in (args.binary,args.reference,args.out)): parser.error('verification requires only --verify-report and --prior')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),args.prior.read_bytes()),sort_keys=True));raise SystemExit(0)
    if args.prior is not None or any(p is None for p in (args.binary,args.reference,args.out)): parser.error('benchmark requires --binary, --reference and --out')
    if args.out.exists(): parser.error('report exists')
    result=run(args.binary,args.reference); raw=(json.dumps(result,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    verify_report(raw,(ROOT/'data/audit/v9/v9.9.3/assin2-pool-replay-v1.json').read_bytes())
    with args.out.open('xb') as stream: stream.write(raw)
    print(json.dumps({w:v['medians'] for w,v in result['variants'].items()}))
