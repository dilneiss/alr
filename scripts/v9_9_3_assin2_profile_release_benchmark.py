"""Measure all explicit lookup profiles in the same release executable."""
import argparse
import json
import os
import platform
import re
import statistics
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_lookup_profiles import PROFILES, check_profile_storage, run as replay_profiles
from v9_9_3_assin2_compact_vocabulary import read_vocab, unpack_bundle
from v9_9_3_assin2_parallel_benchmark import measured_process, validate_parallel
from v9_9_3_assin2_rust_bundle import replay
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import same_number, strict_json

WORKERS = (1, 2, 4, 8, 16)
ROUNDS = 3
FIELDS = ('load_ns','p50_ns','p95_ns','p99_ns','throughput_per_second')


def profile_order(round_index):
    """Each profile occupies every position once per three-round block."""
    i = round_index % len(PROFILES)
    return PROFILES[i:] + PROFILES[:i]


def pareto_frontier(summaries):
    """Minimize p99 and sampled RSS, maximize throughput; no arbitrary score."""
    def dominates(a,b):
        x=(a['throughput_per_second'],-a['p99_ns'],-a['max_sampled_rss_bytes'])
        y=(b['throughput_per_second'],-b['p99_ns'],-b['max_sampled_rss_bytes'])
        return all(i>=j for i,j in zip(x,y)) and any(i>j for i,j in zip(x,y))
    return sorted(k for k,v in summaries.items() if not any(dominates(other,v) for j,other in summaries.items() if j!=k))


def summarize_runs(runs, workers):
    if set(runs)!=set(PROFILES): raise ValueError('profile inventory mismatch')
    summaries={}
    for profile,captures in runs.items():
        if len(captures)!=ROUNDS: raise ValueError('round inventory mismatch')
        for capture in captures:
            validate_parallel([capture['timing']],550,workers)
            memory=capture['memory']
            for field in ('rss_samples','sampled_peak_rss_bytes'):
                if type(memory.get(field)) is not int or memory[field]<=0: raise ValueError('invalid RSS')
            peak=memory.get('sampled_windows_peak_working_set_bytes')
            if peak is not None and (type(peak) is not int or peak<memory['sampled_peak_rss_bytes']): raise ValueError('invalid working-set peak')
        summaries[profile]={**{f:statistics.median(r['timing'][f] for r in captures) for f in FIELDS},
                            'max_sampled_rss_bytes':max(r['memory']['sampled_peak_rss_bytes'] for r in captures)}
    return summaries


def verify_report(raw, prior_raw):
    """Reconcile a saved report without the executables, model assets or datasets."""
    report,prior=strict_json(raw),strict_json(prior_raw)
    fields=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                runtime_artifact=False,reused_validation=True,profiles=list(PROFILES),workers=list(WORKERS),rounds=ROUNDS)
    for field,expected in fields.items():
        value=report.get(field)
        if type(value) is not type(expected) or value!=expected: raise ValueError('invalid report field: '+field)
    for field in ('binary_sha256','reference_sha256','script_sha256','prior_report_sha256'):
        if not isinstance(report.get(field),str) or not re.fullmatch(r'[0-9a-f]{64}',report[field]): raise ValueError('invalid digest')
    if report['prior_report_sha256']!=sha(prior_raw) or report['reference_sha256']!=prior['reference_sha256'] or report['binary_sha256'] in (prior['binary_sha256'],prior['reference_sha256']):
        raise ValueError('provenance mismatch')
    if type(report.get('binary_bytes')) is not int or report['binary_bytes']<=0: raise ValueError('invalid executable size')
    for field,count in (('explicit_decision_comparisons',18180),('explicit_probability_comparisons',36360)):
        if type(report.get(field)) is not int or report[field]!=count or prior[field]!=count: raise ValueError('parity inventory mismatch')
    if set(report['variants'])!={'int8','int16'}: raise ValueError('width inventory mismatch')
    run_count=predictions=0
    for width,variant in report['variants'].items():
        if variant['bundle_sha256']!=prior['variants'][width]['layouts']['compact']['bundle_sha256']: raise ValueError('bundle identity mismatch')
        for field in ('runs','medians','pareto'):
            if set(variant[field])!={str(n) for n in WORKERS}: raise ValueError('worker inventory mismatch')
        for n in WORKERS:
            captures=variant['runs'][str(n)]
            expected=summarize_runs(captures,n)
            actual=variant['medians'][str(n)]
            if set(actual)!=set(expected): raise ValueError('summary profile inventory mismatch')
            for profile,summary in expected.items():
                if set(actual[profile])!=set(summary) or any(not same_number(actual[profile][k],v) for k,v in summary.items()):
                    raise ValueError('summary mismatch')
            if variant['pareto'][str(n)]!=pareto_frontier(expected): raise ValueError('Pareto frontier mismatch')
            for runs in captures.values():
                run_count+=len(runs)
                predictions+=sum(r['timing']['exact_predictions'] for r in runs)
    if run_count!=90 or predictions!=495000: raise ValueError('total work mismatch')
    return dict(report_sha256=sha(raw),runs=run_count,exact_predictions=predictions,verified_summary=True,formal_qualification=False)


def run(binary, reference):
    import psutil
    audit=ROOT/'data/audit/v9/v9.9.3'
    paths=[audit/n for n in ('assin2-lookup-profiles-v1.json','assin2-compact-vocab-v1.json','assin2-quantization-v1.json')]
    snapshots={p:p.read_bytes() for p in paths}; previous,compact,quant=(json.loads(snapshots[p]) for p in paths)
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']: raise ValueError('dataset identity mismatch')
    pins={binary:sha(binary.read_bytes()),reference:sha(reference.read_bytes())}
    if pins[reference]!=previous['reference_sha256'] or pins[binary] in (pins[reference],previous['binary_sha256']):
        raise ValueError('release candidate identity mismatch')
    # The same full parity audit runs against the new release candidate.
    parity=replay_profiles(binary,reference)
    if parity['variants']!=previous['variants'] or parity['explicit_decision_comparisons']!=previous['explicit_decision_comparisons']:
        raise ValueError('release profile parity drift')
    source=ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl';raw=source.read_bytes();pins[source]=sha(raw)
    if pins[source]!=quant['partition_sha256']['validation']: raise ValueError('partition drift')
    rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
    if len(rows)!=550: raise ValueError('validation inventory mismatch')
    payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
    variants={}
    for width in ('int8','int16'):
        bundle=ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel';data=bundle.read_bytes();pins[bundle]=sha(data)
        if pins[bundle]!=compact['variants'][width]['compact_sha256']: raise ValueError('bundle identity mismatch')
        groups=read_vocab(unpack_bundle(data)[2],True)
        args=[str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        for profile in PROFILES:
            stats=check_profile_storage(replay(args+['--vocab-storage','--profile',profile],''),groups,profile)
            if stats!=previous['variants'][width]['storage'][profile]: raise ValueError('storage drift')
        runs={str(n):{p:[] for p in PROFILES} for n in WORKERS}
        for r in range(ROUNDS):
            for n in (WORKERS if r%2==0 else reversed(WORKERS)):
                for profile in profile_order(r):
                    records,memory=measured_process(args+['--bench-threads',str(n),'--profile',profile],payload)
                    timing=validate_parallel(records,len(rows),n)
                    runs[str(n)][profile].append(dict(timing=timing,memory=memory))
        medians={n:summarize_runs(captures,int(n)) for n,captures in runs.items()}
        variants[width]=dict(bundle_sha256=pins[bundle],runs=runs,medians=medians,pareto={n:pareto_frontier(m) for n,m in medians.items()})
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                binary_sha256=pins[binary],binary_bytes=binary.stat().st_size,reference_sha256=pins[reference],script_sha256=sha(Path(__file__).read_bytes()),
                prior_report_sha256=sha(snapshots[paths[0]]),profiles=PROFILES,workers=WORKERS,rounds=ROUNDS,host=platform.platform(),
                logical_cpus=os.cpu_count(),physical_cpus=psutil.cpu_count(logical=False),psutil_version=psutil.__version__,
                explicit_decision_comparisons=parity['explicit_decision_comparisons'],explicit_probability_comparisons=parity['explicit_probability_comparisons'],
                scope='same release binary, compact serialized bundles, rotating profile order, sampled whole-process RSS, fixed 5500 predictions per run; no automatic selection',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out','verify-report','prior'): parser.add_argument('--'+name,type=Path)
    args=parser.parse_args()
    if args.verify_report is not None:
        if args.prior is None or any(p is not None for p in (args.binary,args.reference,args.out)): parser.error('verification requires only --verify-report and --prior')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),args.prior.read_bytes()),sort_keys=True))
        raise SystemExit(0)
    if args.prior is not None or any(p is None for p in (args.binary,args.reference,args.out)): parser.error('benchmark requires --binary, --reference and --out')
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary,args.reference)
    raw=(json.dumps(report,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    prior_raw=(ROOT/'data/audit/v9/v9.9.3/assin2-lookup-profiles-v1.json').read_bytes()
    verify_report(raw,prior_raw)
    with args.out.open('x',encoding='utf8') as f:
        f.write(raw.decode('utf8'))
    print(json.dumps({k:v['medians'] for k,v in report['variants'].items()}))
