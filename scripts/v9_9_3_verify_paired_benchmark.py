"""Independently reconcile recorded paired benchmark summaries.

This checks internal evidence consistency, not authenticity of measurements,
scientific qualification, or production performance.
"""
import argparse
import json
import math
import re
import statistics
from pathlib import Path

from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_parallel_benchmark import validate_parallel

WORKERS = (1, 2, 4, 8, 16)
ROUNDS = 3
FIELDS = ('p50_ns', 'p95_ns', 'p99_ns', 'throughput_per_second', 'load_ns')


def strict_json(raw):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError('duplicate JSON key')
            result[key] = value
        return result

    def invalid(value):
        raise ValueError(f'invalid JSON constant {value}')

    return json.loads(raw, object_pairs_hook=unique, parse_constant=invalid)


def same_number(actual, expected):
    return type(actual) in (int, float) and math.isfinite(actual) and math.isclose(actual, expected, rel_tol=1e-12, abs_tol=0.)


def verify_report(raw, prior_raw):
    report, prior = strict_json(raw), strict_json(prior_raw)
    for field, expected in dict(schema=1, development_only=True, formal_qualification=False,
                                promotion_eligible=False, runtime_artifact=False, reused_validation=True,
                                rounds=ROUNDS, workers=list(WORKERS)).items():
        value = report.get(field)
        if type(value) is not type(expected) or value != expected:
            raise ValueError(f'invalid report field: {field}')
    if report['prior_report_sha256'] != sha(prior_raw):
        raise ValueError('prior report digest mismatch')
    expected_baseline = prior.get('candidate_sha256', prior.get('binary_sha256'))
    for field in ('baseline_sha256', 'candidate_sha256', 'script_sha256'):
        if not isinstance(report.get(field), str) or not re.fullmatch(r'[0-9a-f]{64}', report[field]):
            raise ValueError('invalid identity digest')
    if report['baseline_sha256'] != expected_baseline or report['baseline_sha256'] == report['candidate_sha256']:
        raise ValueError('binary identity mismatch')
    if type(report.get('candidate_bytes')) is not int or report['candidate_bytes'] <= 0:
        raise ValueError('invalid executable size')
    if set(report['variants']) != {'int8', 'int16'} or set(prior['variants']) != {'int8', 'int16'}:
        raise ValueError('invalid variant inventory')
    run_count = predictions = 0
    for width, variant in report['variants'].items():
        previous = prior['variants'][width]
        if variant['bundle_sha256'] != previous['bundle_sha256'] or variant['parity'] != previous['parity']:
            raise ValueError('frozen bundle or parity mismatch')
        if set(variant['parity']) != {'calibration', 'validation'}:
            raise ValueError('invalid parity inventory')
        for role, count in (('calibration', 965), ('validation', 550)):
            p = variant['parity'][role]
            if p['rows'] != count or p['metrics']['rows'] != count or p['changed_decisions'] != 0 or p['max_probability_error'] != 0:
                raise ValueError('invalid frozen parity')
        expected_workers = {str(n) for n in WORKERS}
        if set(variant['runs']) != expected_workers or set(variant['medians']) != expected_workers:
            raise ValueError('invalid worker inventory')
        for workers in WORKERS:
            runs = variant['runs'][str(workers)]
            summary = variant['medians'][str(workers)]
            if set(runs) != {'baseline', 'candidate'} or set(summary) != {'baseline', 'candidate', 'throughput_ratio', 'p50_reduction'}:
                raise ValueError('invalid paired inventory')
            medians = {}
            for version, captures in runs.items():
                if len(captures) != ROUNDS:
                    raise ValueError('invalid round inventory')
                for capture in captures:
                    timing = validate_parallel([capture['timing']], 550, workers)
                    memory = capture['memory']
                    for field in ('rss_samples', 'sampled_peak_rss_bytes'):
                        if type(memory.get(field)) is not int or memory[field] <= 0:
                            raise ValueError('invalid RSS measurement')
                    peak = memory.get('sampled_windows_peak_working_set_bytes')
                    if peak is not None and (type(peak) is not int or peak < memory['sampled_peak_rss_bytes']):
                        raise ValueError('invalid working-set peak')
                    run_count += 1
                    predictions += timing['exact_predictions']
                m = {field: statistics.median(r['timing'][field] for r in captures) for field in FIELDS}
                m['max_sampled_rss_bytes'] = max(r['memory']['sampled_peak_rss_bytes'] for r in captures)
                if set(summary[version]) != set(m) or any(not same_number(summary[version][key], value) for key, value in m.items()):
                    raise ValueError('reported median or RSS mismatch')
                medians[version] = m
            a, b = medians['baseline'], medians['candidate']
            if not same_number(summary['throughput_ratio'], b['throughput_per_second']/a['throughput_per_second']) or not same_number(summary['p50_reduction'], 1-b['p50_ns']/a['p50_ns']):
                raise ValueError('reported improvement mismatch')
    return dict(report_sha256=sha(raw), prior_report_sha256=sha(prior_raw), runs=run_count,
                exact_predictions=predictions, verified_summary=True, formal_qualification=False)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--report', type=Path, required=True)
    parser.add_argument('--prior', type=Path, required=True)
    args = parser.parse_args()
    print(json.dumps(verify_report(args.report.read_bytes(), args.prior.read_bytes()), sort_keys=True))
