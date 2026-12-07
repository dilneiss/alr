"""Compare uncached, sequential-cache and parallel-preparation pools in one release executable."""
import argparse
import json
import platform
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_batch_release_benchmark import summarize, validate_capture
from v9_9_3_assin2_parallel_benchmark import measured_process
from v9_9_3_assin2_prepared_batch_replay import run as replay_shared, verify_report as verify_shared
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import same_number, strict_json

MODES = ('pool', 'shared', 'prepared')
CONFIGS = ((1, 1), (64, 4), (64, 16), (256, 4), (256, 16))
ROUNDS = 3
NAMES = ('assin2-prepared-batch-v1.json', 'assin2-batch-replay-v1.json',
         'assin2-parallel-batch-replay-v1.json', 'assin2-pool-arena-v1.json',
         'assin2-shared-batch-release-v1.json', 'assin2-quantization-v1.json', 'assin2-shared-batch-v1.json')


def key(config):
    return '-'.join(map(str, config))


def verify_report(raw, shared_raw, prior_release_raw):
    report, shared, prior = map(strict_json, (raw, shared_raw, prior_release_raw))
    expected = dict(schema=1, development_only=True, formal_qualification=False,
                    promotion_eligible=False, runtime_artifact=False, reused_validation=True,
                    profile='compact', rounds=ROUNDS, modes=list(MODES),
                    configurations=[list(c) for c in CONFIGS],
                    shared_report_sha256=sha(shared_raw), prior_release_sha256=sha(prior_release_raw),
                    reference_sha256=shared['reference_sha256'], decision_comparisons=81810,
                    probability_comparisons=163620, rejected_controls=78)
    for field, value in expected.items():
        if type(report.get(field)) is not type(value) or report[field] != value:
            raise ValueError('invalid report field: '+field)
    for field in ('binary_sha256', 'script_sha256'):
        if not isinstance(report.get(field), str) or not re.fullmatch(r'[0-9a-f]{64}', report[field]):
            raise ValueError('invalid digest')
    if report['binary_sha256'] in (shared['binary_sha256'], prior['binary_sha256'], shared['reference_sha256']):
        raise ValueError('candidate identity mismatch')
    if type(report.get('binary_bytes')) is not int or report['binary_bytes'] <= 0:
        raise ValueError('invalid executable size')
    if set(report['variants']) != {'int8', 'int16'}:
        raise ValueError('width inventory mismatch')
    count = predictions = 0
    for width, variant in report['variants'].items():
        if variant['bundle_sha256'] != shared['variants'][width]['bundle_sha256'] or variant['bundle_sha256'] != prior['variants'][width]['bundle_sha256']:
            raise ValueError('bundle identity mismatch')
        if variant['parity'] != shared['variants'][width]:
            raise ValueError('release parity mismatch')
        if any(set(variant[f]) != {key(c) for c in CONFIGS} for f in ('runs', 'medians')):
            raise ValueError('configuration inventory mismatch')
        for config in CONFIGS:
            k = key(config); runs = variant['runs'][k]; medians = variant['medians'][k]
            if set(runs) != set(MODES) or set(medians) != set(MODES):
                raise ValueError('mode inventory mismatch')
            for mode in MODES:
                expected_summary = summarize(runs[mode], (mode, *config))
                observed = medians[mode]
                if set(observed) != set(expected_summary) or any(not same_number(observed[f],v) for f,v in expected_summary.items()):
                    raise ValueError('summary mismatch')
                count += len(runs[mode]); predictions += sum(r['timing']['exact_predictions'] for r in runs[mode])
    if (count, predictions) != (90, 495000):
        raise ValueError('incomplete timing inventory')
    return dict(runs=count, exact_predictions=predictions, formal_qualification=False, report_sha256=sha(raw))


def run(binary, reference):
    audit = ROOT/'data/audit/v9/v9.9.3'
    paths = [audit/n for n in NAMES]; snapshots = [p.read_bytes() for p in paths]
    shared, _, _, _, prior, quant, _ = map(strict_json, snapshots)
    verify_shared(*snapshots[:4], snapshots[6])
    inventory = verify(ROOT)
    if inventory['manifest_sha256'] != quant['source_manifest_sha256']:
        raise ValueError('dataset mismatch')
    pins = {p:sha(p.read_bytes()) for p in (binary, reference)}
    if pins[reference] != shared['reference_sha256'] or pins[binary] in (pins[reference], shared['binary_sha256'], prior['binary_sha256']):
        raise ValueError('binary identity mismatch')
    parity = replay_shared(binary, reference)
    if parity['variants'] != shared['variants'] or any(parity[f] != shared[f] for f in ('decision_comparisons','probability_comparisons','rejected_controls')):
        raise ValueError('release parity drift')
    path = ROOT/'data/datasets/dev_export'/VERSION/'validation.jsonl'; raw = path.read_bytes(); pins[path] = sha(raw)
    if pins[path] != quant['partition_sha256']['validation']:
        raise ValueError('partition mismatch')
    rows = [strict_json(line) for line in raw.splitlines() if line.strip()]
    if len(rows) != 550: raise ValueError('row inventory mismatch')
    payload = ''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
    variants = {}
    for width in ('int8','int16'):
        bundle = ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'; pins[bundle] = sha(bundle.read_bytes())
        if pins[bundle] != shared['variants'][width]['bundle_sha256'] or pins[bundle] != prior['variants'][width]['bundle_sha256']:
            raise ValueError('bundle mismatch')
        args = [str(binary.resolve()),str(bundle.resolve()),pins[bundle]]
        runs = {key(c):{mode:[] for mode in MODES} for c in CONFIGS}
        for i in range(ROUNDS):
            for config in CONFIGS if i%2==0 else reversed(CONFIGS):
                for mode in MODES[i:]+MODES[:i]:
                    spec = (mode,*config)
                    records, memory = measured_process(args+['--bench-batch',*map(str,spec),'--profile','compact'],payload)
                    if len(records)!=1: raise ValueError('unexpected output')
                    capture = dict(timing=records[0],memory=memory)
                    validate_capture(capture,spec); runs[key(config)][mode].append(capture)
        medians = {key(c):{mode:summarize(runs[key(c)][mode],(mode,*c)) for mode in MODES} for c in CONFIGS}
        variants[width] = dict(bundle_sha256=pins[bundle],parity=parity['variants'][width],runs=runs,medians=medians)
    if verify(ROOT)!=inventory or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=raw for p,raw in zip(paths,snapshots)):
        raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                reused_validation=True,profile='compact',rounds=ROUNDS,modes=MODES,configurations=CONFIGS,
                shared_report_sha256=sha(snapshots[0]),prior_release_sha256=sha(snapshots[4]),binary_sha256=pins[binary],binary_bytes=binary.stat().st_size,
                reference_sha256=pins[reference],script_sha256=sha(Path(__file__).read_bytes()),host=platform.platform(),
                decision_comparisons=parity['decision_comparisons'],probability_comparisons=parity['probability_comparisons'],rejected_controls=parity['rejected_controls'],
                scope='same release executable; uncached, sequential and parallel preparation; cache preparation included in chunk latency and throughput; size-one control; sampled whole-process RSS',variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out','verify-report'): parser.add_argument('--'+name,type=Path)
    args=parser.parse_args(); audit=ROOT/'data/audit/v9/v9.9.3'
    if args.verify_report is not None:
        if any(p is not None for p in (args.binary,args.reference,args.out)): parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),(audit/NAMES[0]).read_bytes(),(audit/NAMES[4]).read_bytes()),sort_keys=True));raise SystemExit(0)
    if any(p is None for p in (args.binary,args.reference,args.out)): parser.error('benchmark requires --binary, --reference and --out')
    if args.out.exists(): parser.error('report exists')
    result=run(args.binary,args.reference);raw=(json.dumps(result,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw,(audit/NAMES[0]).read_bytes(),(audit/NAMES[4]).read_bytes()),sort_keys=True))
    with args.out.open('xb') as stream:stream.write(raw)
