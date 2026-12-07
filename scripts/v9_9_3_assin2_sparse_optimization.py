"""Compare a native sparse optimization against the pinned bundle baseline.

Development-only engineering replay; no model, data or threshold changes.
"""
import argparse
import json
import statistics
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_rust_bundle import prediction_error, replay, validate_benchmark
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify

ROUNDS = 3
TIMING_FIELDS = ('p50_ns', 'p95_ns', 'p99_ns', 'throughput_per_second', 'load_ns')


def run(baseline, candidate):
    audit = ROOT / 'data/audit/v9/v9.9.3'
    report_path = audit / 'assin2-bundle-replay-v1.json'
    quant_path = audit / 'assin2-quantization-v1.json'
    report_bytes, quant_bytes = report_path.read_bytes(), quant_path.read_bytes()
    prior, quant = json.loads(report_bytes), json.loads(quant_bytes)
    verified = verify(ROOT)
    if quant['source_manifest_sha256'] != verified['manifest_sha256']:
        raise ValueError('development inventory identity mismatch')
    pins = {baseline: sha(baseline.read_bytes()), candidate: sha(candidate.read_bytes())}
    if pins[baseline] != prior['binary_sha256'] or pins[baseline] == pins[candidate]:
        raise ValueError('baseline identity or candidate identity mismatch')
    output = {}
    for width in ('int8', 'int16'):
        bundle = ROOT / f'target/assin2-bundle-replay-v1/relation-{width}.alrrel'
        digest = sha(bundle.read_bytes())
        if digest != prior['variants'][width]['bundle_sha256']:
            raise ValueError('bundle identity mismatch')
        pins[bundle] = digest
        commands = {k: [str(p.resolve()), str(bundle.resolve()), digest] for k, p in
                    (('baseline', baseline), ('candidate', candidate))}
        results = {}
        for role in ('calibration', 'validation'):
            path = ROOT / 'data/datasets/dev_export' / VERSION / f'{role}.jsonl'
            data = path.read_bytes()
            pins[path] = sha(data)
            if pins[path] != quant['partition_sha256'][role]:
                raise ValueError('partition drift')
            rows = [json.loads(line) for line in data.splitlines() if line.strip()]
            payload = ''.join(json.dumps({k: r[k] for k in ('premise', 'hypothesis')}, ensure_ascii=True)+'\n' for r in rows)
            before, after = (replay(commands[k], payload) for k in ('baseline', 'candidate'))
            error = prediction_error(before, after, len(rows))
            metrics = summarize(labels(rows), [r['decision'] for r in after])
            if metrics != prior['variants'][width]['roles'][role]['metrics']:
                raise ValueError('frozen baseline metric mismatch')
            results[role] = dict(rows=len(rows), changed_decisions=0, max_probability_error=error, metrics=metrics)
            if role == 'validation':
                # Alternate order, in separate processes on the same host.
                # Both binaries use their identical built-in warmup/timing protocol.
                timings = {k: [] for k in commands}
                for i in range(ROUNDS):
                    order = ('baseline', 'candidate') if i % 2 == 0 else ('candidate', 'baseline')
                    for k in order:
                        timings[k].append(validate_benchmark(replay(commands[k]+['--bench'], payload), len(rows)))
                medians = {k: {field: statistics.median(r[field] for r in values) for field in TIMING_FIELDS}
                           for k, values in timings.items()}
        output[width] = dict(bundle_sha256=digest, roles=results, benchmark_runs=timings, benchmark_medians=medians,
                             p50_reduction=1-medians['candidate']['p50_ns']/medians['baseline']['p50_ns'],
                             throughput_ratio=medians['candidate']['throughput_per_second']/medians['baseline']['throughput_per_second'])
    if verify(ROOT) != verified or any(sha(p.read_bytes()) != digest for p, digest in pins.items()) or report_path.read_bytes() != report_bytes or quant_path.read_bytes() != quant_bytes:
        raise ValueError('input drift')
    return dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False,
                runtime_artifact=False, reused_validation=True, baseline_report_sha256=sha(report_bytes),
                baseline_sha256=pins[baseline], candidate_sha256=pins[candidate],
                candidate_bytes=candidate.stat().st_size, script_sha256=sha(Path(__file__).read_bytes()),
                benchmark_scope='three alternating-order runs per width and binary, 5500 native predictions per run; single thread; excludes JSON and startup', variants=output)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('baseline', 'candidate', 'out'):
        parser.add_argument('--'+name, type=Path, required=True)
    args = parser.parse_args()
    if args.out.exists():
        parser.error('report exists')
    result = run(args.baseline, args.candidate)
    with args.out.open('x', encoding='utf8') as stream:
        json.dump(result, stream, indent=2, sort_keys=True, allow_nan=False)
        stream.write('\n')
    print(json.dumps({k: v['benchmark_medians'] for k, v in result['variants'].items()}))
