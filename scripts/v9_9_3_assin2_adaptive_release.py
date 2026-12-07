"""Compare the frozen adaptive rule against both unconditional schedulers."""
import argparse
import json
import platform
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_adaptive_batch_replay import run as replay_adaptive, verify_report as verify_adaptive
from v9_9_3_assin2_adaptive_policy_profile import CONFIGS, POLICY, SAMPLE, WORKLOADS, inventory, key, order, validate, verify_report as verify_policy
from v9_9_3_assin2_batch_release_benchmark import summarize
from v9_9_3_assin2_parallel_benchmark import measured_process
from v9_9_3_assin2_rust_bundle import replay
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify
from v9_9_3_verify_paired_benchmark import same_number, strict_json

MODES = ('pool', 'balanced', 'adaptive')
ROUNDS = 3
NAMES = ('assin2-adaptive-policy-debug-v1.json', 'assin2-adaptive-batch-v1.json', 'assin2-balanced-release-v1.json', 'assin2-quantization-v1.json')
PREDECESSORS = ('assin2-batch-replay-v1.json', 'assin2-parallel-batch-replay-v1.json', 'assin2-pool-arena-v1.json',
                'assin2-shared-batch-v1.json', 'assin2-prepared-batch-v1.json', 'assin2-balanced-batch-v1.json')


def verify_report(raw, debug_raw, parity_raw, prior_raw, quant_raw):
    r, debug, parity, prior, quant = map(strict_json, (raw, debug_raw, parity_raw, prior_raw, quant_raw))
    verify_policy(debug_raw, prior_raw, quant_raw, parity_raw)
    fields = dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False, runtime_artifact=False,
                  train_only_benchmark=True, prior_development_exposure=True, build='release', profile='compact', policy=POLICY,
                  rounds=ROUNDS, modes=list(MODES), workloads=list(WORKLOADS), configurations=[list(c) for c in CONFIGS],
                  debug_report_sha256=sha(debug_raw), parity_report_sha256=sha(parity_raw), prior_report_sha256=sha(prior_raw),
                  quantization_report_sha256=sha(quant_raw), partition_sha256=quant['partition_sha256']['train'],
                  reference_sha256=parity['reference_sha256'], sample_indices=list(SAMPLE), row_costs=debug['row_costs'],
                  chunk_inventory=debug['chunk_inventory'], decision_comparisons=81810, probability_comparisons=163620, rejected_controls=78)
    for k, v in fields.items():
        if type(r.get(k)) is not type(v) or r[k] != v:
            raise ValueError('invalid field: '+k)
    for k in ('binary_sha256', 'script_sha256'):
        if not isinstance(r.get(k), str) or not re.fullmatch(r'[0-9a-f]{64}', r[k]):
            raise ValueError('invalid digest')
    if r['binary_sha256'] in (debug['binary_sha256'], prior['binary_sha256'], parity['reference_sha256']) or type(r.get('binary_bytes')) is not int or r['binary_bytes'] <= 0:
        raise ValueError('invalid executable identity')
    if set(r['variants']) != {'int8', 'int16'}:
        raise ValueError('width inventory mismatch')
    runs = predictions = profiled = branches = balanced = 0
    for width, variant in r['variants'].items():
        if variant['bundle_sha256'] != parity['variants'][width]['bundle_sha256'] or variant['parity'] != parity['variants'][width] or set(variant['workloads']) != set(WORKLOADS):
            raise ValueError('bundle or workload mismatch')
        for workload, work in variant['workloads'].items():
            if any(set(work[k]) != {key(c) for c in CONFIGS} for k in ('runs', 'medians', 'profiles')):
                raise ValueError('configuration mismatch')
            for c in CONFIGS:
                k = key(c)
                if set(work['runs'][k]) != set(MODES) or set(work['medians'][k]) != set(MODES):
                    raise ValueError('mode mismatch')
                for mode in MODES:
                    captures = work['runs'][k][mode]
                    expected = summarize(captures, (mode, *c))
                    actual = work['medians'][k][mode]
                    if set(actual) != set(expected) or any(not same_number(actual[f], v) for f, v in expected.items()):
                        raise ValueError('summary mismatch')
                    runs += len(captures)
                    predictions += sum(x['timing']['exact_predictions'] for x in captures)
                profile = work['profiles'][k]
                summary = validate(profile['record'], c, r['chunk_inventory'][workload][k])
                if profile['summary'] != summary or any(type(v) is not int for v in profile['summary'].values()):
                    raise ValueError('profile summary mismatch')
                profiled += summary['rows']
                branches += summary['batches']
                balanced += summary['balanced_batches']
    if (runs, predictions, profiled, branches, balanced) != (216, 1188000, 132000, 1440, 240):
        raise ValueError('incomplete experiment')
    return dict(runs=runs, exact_predictions=predictions, profiled_predictions=profiled, branch_checks=branches,
                balanced_batches=balanced, formal_qualification=False, report_sha256=sha(raw))


def run(binary, reference):
    audit = ROOT/'data/audit/v9/v9.9.3'
    paths = [audit/n for n in NAMES+PREDECESSORS]
    raws = [p.read_bytes() for p in paths]
    debug, parity, prior, quant = map(strict_json, raws[:4])
    verify_adaptive(raws[1], *raws[4:])
    verify_policy(raws[0], raws[2], raws[3], raws[1])
    verified = verify(ROOT)
    pins = {p: sha(p.read_bytes()) for p in (binary, reference, Path(__file__))}
    if verified['manifest_sha256'] != quant['source_manifest_sha256'] or pins[reference] != parity['reference_sha256'] or pins[binary] in (pins[reference], debug['binary_sha256'], prior['binary_sha256']):
        raise ValueError('source or binary mismatch')
    fresh = replay_adaptive(binary, reference)
    if fresh['variants'] != parity['variants'] or any(fresh[k] != parity[k] for k in ('decision_comparisons', 'probability_comparisons', 'rejected_controls')):
        raise ValueError('release parity mismatch')
    source = ROOT/'data/datasets/dev_export'/VERSION/'train.jsonl'
    raw = source.read_bytes(); pins[source] = sha(raw)
    if pins[source] != quant['partition_sha256']['train']:
        raise ValueError('partition mismatch')
    full = [strict_json(line) for line in raw.splitlines()]
    if len(full) != 5370:
        raise ValueError('train inventory mismatch')
    rows = [{k: full[i][k] for k in ('premise', 'hypothesis')} for i in SAMPLE]
    costs = [1+sum(len(t.encode('utf8')) for t in row.values()) for row in rows]
    inventories = {w: {key(c): inventory(costs, c, w) for c in CONFIGS} for w in WORKLOADS}
    if costs != debug['row_costs'] or inventories != debug['chunk_inventory']:
        raise ValueError('frozen workload mismatch')
    variants = {}
    for width in ('int8', 'int16'):
        bundle = ROOT/f'target/assin2-compact-vocab-v1/relation-{width}.alrrel'; pins[bundle] = sha(bundle.read_bytes())
        if pins[bundle] != parity['variants'][width]['bundle_sha256']:
            raise ValueError('bundle mismatch')
        args = [str(binary.resolve()), str(bundle.resolve()), pins[bundle]]
        workloads = {w: dict(runs={key(c): {m: [] for m in MODES} for c in CONFIGS}, profiles={}) for w in WORKLOADS}
        for round in range(ROUNDS):
            for w in WORKLOADS[round:]+WORKLOADS[:round]:
                for c in CONFIGS if round%2 == 0 else reversed(CONFIGS):
                    k = key(c)
                    payload = ''.join(json.dumps(rows[i], ensure_ascii=True)+'\n' for i in order(costs, c[0], w))
                    for mode in MODES[round:]+MODES[:round]:
                        result, memory = measured_process(args+['--bench-batch', mode, *map(str, c), '--profile', 'compact'], payload)
                        if len(result) != 1:
                            raise ValueError('unexpected benchmark output')
                        workloads[w]['runs'][k][mode].append(dict(timing=result[0], memory=memory))
            print('completed', width, 'round', round+1, flush=True)
        # Separate instrumented pass: do not mix phase instrumentation with timing.
        for w, work in workloads.items():
            work['medians'] = {key(c): {m: summarize(work['runs'][key(c)][m], (m, *c)) for m in MODES} for c in CONFIGS}
            for c in CONFIGS:
                k = key(c); payload = ''.join(json.dumps(rows[i], ensure_ascii=True)+'\n' for i in order(costs, c[0], w))
                result = replay(args+['--profile-batch', 'adaptive', *map(str, c), '--profile', 'compact'], payload)
                if len(result) != 1:
                    raise ValueError('unexpected profile output')
                work['profiles'][k] = dict(record=result[0], summary=validate(result[0], c, inventories[w][k]))
        variants[width] = dict(bundle_sha256=pins[bundle], parity=fresh['variants'][width], workloads=workloads)
    if verify(ROOT) != verified or any(sha(p.read_bytes()) != d for p, d in pins.items()) or any(p.read_bytes() != v for p, v in zip(paths, raws)):
        raise ValueError('source drift')
    return dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False, runtime_artifact=False,
                train_only_benchmark=True, prior_development_exposure=True, build='release', profile='compact', policy=POLICY,
                rounds=ROUNDS, modes=MODES, workloads=WORKLOADS, configurations=CONFIGS, debug_report_sha256=sha(raws[0]),
                parity_report_sha256=sha(raws[1]), prior_report_sha256=sha(raws[2]), quantization_report_sha256=sha(raws[3]),
                partition_sha256=pins[source], reference_sha256=pins[reference], binary_sha256=pins[binary], script_sha256=pins[Path(__file__)],
                binary_bytes=binary.stat().st_size, host=platform.platform(), sample_indices=SAMPLE, row_costs=costs, chunk_inventory=inventories,
                decision_comparisons=81810, probability_comparisons=163620, rejected_controls=78, variants=variants,
                scope='same-binary timing; frozen train sample; synthetic within-batch orders; separate branch diagnostics; no production promotion')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('binary', 'reference', 'out', 'verify-report'):
        parser.add_argument('--'+name, type=Path)
    args = parser.parse_args(); audit = ROOT/'data/audit/v9/v9.9.3'; pins = [(audit/n).read_bytes() for n in NAMES]
    if args.verify_report:
        if any(x is not None for x in (args.binary, args.reference, args.out)):
            parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(), *pins)))
        raise SystemExit(0)
    if any(x is None for x in (args.binary, args.reference, args.out)) or args.out.exists():
        parser.error('binary, reference and new output required')
    report = run(args.binary, args.reference)
    raw = (json.dumps(report, sort_keys=True, indent=2, allow_nan=False)+'\n').encode('utf8')
    print(json.dumps(verify_report(raw, *pins)))
    with args.out.open('xb') as f:
        f.write(raw)
