"""Paired release measurement of reusable pool input arenas."""
import argparse
import json
import re
import platform
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_batch_release_benchmark import key, summarize, validate_capture, verify_report as verify_baseline
from v9_9_3_assin2_parallel_benchmark import measured_process
from v9_9_3_assin2_pool_arena_replay import run as replay_arena, verify_report as verify_arena
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import same_number, strict_json

CONFIGS = tuple(('pool', size, workers) for size in (64, 256) for workers in (4, 16))
VERSIONS = ('baseline', 'arena')
ROUNDS = 3


def verify_report(raw, baseline_raw, arena_raw):
    report, baseline, arena = map(strict_json, (raw, baseline_raw, arena_raw))
    expected = dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False,
                    runtime_artifact=False, reused_validation=True, profile='compact', rounds=ROUNDS,
                    configurations=[list(c) for c in CONFIGS], prior_report_sha256=sha(baseline_raw),
                    arena_report_sha256=sha(arena_raw), baseline_sha256=baseline['binary_sha256'],
                    reference_sha256=arena['reference_sha256'])
    for field, value in expected.items():
        if type(report.get(field)) is not type(value) or report[field] != value:
            raise ValueError('invalid field: '+field)
    for field in ('candidate_sha256', 'script_sha256'):
        if not isinstance(report.get(field), str) or not re.fullmatch(r'[0-9a-f]{64}', report[field]):
            raise ValueError('invalid digest')
    if report['candidate_sha256'] in (report['baseline_sha256'], arena['binary_sha256'], report['reference_sha256']):
        raise ValueError('candidate identity mismatch')
    if type(report.get('candidate_bytes')) is not int or report['candidate_bytes'] <= 0:
        raise ValueError('invalid binary size')
    if set(report['variants']) != {'int8','int16'}:
        raise ValueError('width inventory mismatch')
    count = predictions = 0
    for width, variant in report['variants'].items():
        if variant['bundle_sha256'] != baseline['variants'][width]['bundle_sha256'] or variant['parity'] != arena['variants'][width]:
            raise ValueError('bundle or parity mismatch')
        if variant['bundle_sha256'] != arena['variants'][width]['bundle_sha256']:
            raise ValueError('arena bundle mismatch')
        if any(set(variant[f]) != {key(c) for c in CONFIGS} for f in ('runs','medians')):
            raise ValueError('configuration inventory mismatch')
        for config in CONFIGS:
            k = key(config)
            captures, summaries = variant['runs'][k], variant['medians'][k]
            if set(captures) != set(VERSIONS) or set(summaries) != set(VERSIONS):
                raise ValueError('version inventory mismatch')
            for version in VERSIONS:
                runs = captures[version]
                expected_summary = summarize(runs, config)
                observed_summary = summaries[version]
                if set(observed_summary) != set(expected_summary) or any(not same_number(observed_summary[f],v) for f,v in expected_summary.items()):
                    raise ValueError('summary mismatch')
                count += len(runs)
                predictions += sum(r['timing']['exact_predictions'] for r in runs)
    if (count, predictions) != (48,264000):
        raise ValueError('incomplete timing inventory')
    return dict(runs=count, exact_predictions=predictions, formal_qualification=False, report_sha256=sha(raw))


def run(baseline, candidate, reference):
    audit = ROOT/'data/audit/v9/v9.9.3'
    names = ('assin2-batch-release-v1.json','assin2-pool-arena-v1.json','assin2-pool-replay-v1.json',
             'assin2-batch-replay-v1.json','assin2-parallel-batch-replay-v1.json','assin2-quantization-v1.json')
    paths = [audit/n for n in names]; snapshots = [p.read_bytes() for p in paths]
    previous, arena, _, _, _, quant = map(strict_json, snapshots)
    verify_baseline(snapshots[0], snapshots[2])
    verify_arena(snapshots[1], *snapshots[2:5])
    inventory = verify(ROOT)
    if inventory['manifest_sha256'] != quant['source_manifest_sha256']:
        raise ValueError('dataset mismatch')
    pins = {p:sha(p.read_bytes()) for p in (baseline,candidate,reference)}
    if pins[baseline] != previous['binary_sha256'] or pins[reference] != arena['reference_sha256']:
        raise ValueError('reference mismatch')
    if pins[candidate] in (pins[baseline],pins[reference],arena['binary_sha256']):
        raise ValueError('candidate identity mismatch')
    parity_raw, _ = replay_arena(candidate, reference)
    parity = strict_json(parity_raw)
    if parity['variants'] != arena['variants']:
        raise ValueError('release parity mismatch')
    path = ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl'; data = path.read_bytes(); pins[path] = sha(data)
    if pins[path] != quant['partition_sha256']['validation']:
        raise ValueError('partition mismatch')
    rows = [json.loads(line) for line in data.splitlines() if line.strip()]
    if len(rows) != 550: raise ValueError('row inventory mismatch')
    payload = ''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
    variants = {}
    for width in ('int8','int16'):
        bundle = ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'; pins[bundle] = sha(bundle.read_bytes())
        if pins[bundle] != previous['variants'][width]['bundle_sha256']:
            raise ValueError('bundle mismatch')
        runs = {key(c):{v:[] for v in VERSIONS} for c in CONFIGS}
        for round_index in range(ROUNDS):
            for config in CONFIGS if round_index%2==0 else reversed(CONFIGS):
                for version in VERSIONS if round_index%2==0 else reversed(VERSIONS):
                    binary = baseline if version=='baseline' else candidate
                    args = [str(binary.resolve()),str(bundle.resolve()),pins[bundle],'--bench-batch',*map(str,config),'--profile','compact']
                    records,memory = measured_process(args,payload)
                    if len(records)!=1: raise ValueError('unexpected output')
                    capture = dict(timing=records[0],memory=memory)
                    validate_capture(capture,config);runs[key(config)][version].append(capture)
        medians = {key(c):{v:summarize(runs[key(c)][v],c) for v in VERSIONS} for c in CONFIGS}
        variants[width] = dict(bundle_sha256=pins[bundle],parity=parity['variants'][width],runs=runs,medians=medians)
    if verify(ROOT)!=inventory or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=raw for p,raw in zip(paths,snapshots)):
        raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                reused_validation=True,profile='compact',rounds=ROUNDS,configurations=CONFIGS,prior_report_sha256=sha(snapshots[0]),
                arena_report_sha256=sha(snapshots[1]),baseline_sha256=pins[baseline],candidate_sha256=pins[candidate],
                reference_sha256=pins[reference],candidate_bytes=candidate.stat().st_size,script_sha256=sha(Path(__file__).read_bytes()),
                host=platform.platform(),scope='alternating old/new release binaries; identical compact bundles; chunk latency; sampled RSS; no allocator-count claim',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('baseline','candidate','reference','out','verify-report'): parser.add_argument('--'+name,type=Path)
    args=parser.parse_args()
    audit=ROOT/'data/audit/v9/v9.9.3'
    if args.verify_report is not None:
        if any(p is not None for p in (args.baseline,args.candidate,args.reference,args.out)):
            parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),(audit/'assin2-batch-release-v1.json').read_bytes(),(audit/'assin2-pool-arena-v1.json').read_bytes())))
        raise SystemExit(0)
    if any(p is None for p in (args.baseline,args.candidate,args.reference,args.out)):
        parser.error('benchmark requires --baseline, --candidate, --reference and --out')
    if args.out.exists(): parser.error('report exists')
    result=run(args.baseline,args.candidate,args.reference)
    raw=(json.dumps(result,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw,(audit/'assin2-batch-release-v1.json').read_bytes(),(audit/'assin2-pool-arena-v1.json').read_bytes())))
    with args.out.open('xb') as stream:stream.write(raw)
