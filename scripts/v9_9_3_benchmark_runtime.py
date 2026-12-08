#!/usr/bin/env python3
"""Paired development-only Decisions runtime comparison with a fixed artifact.

Compare executable revisions using identical inputs, alternating execution
order. Separate unchanged-answer requests from changed-output requests so a
faster but semantically different runtime cannot masquerade as pure speedup.
"""
import argparse
import json
import math
from pathlib import Path

from v9_9_2_eval_decisions import MANIFESTS, load_inventory
from v9_9_3_benchmark_candidate import measure, percentile, sha, summarize
from v9_9_3_build_evidence import source_snapshot


def paired_summary(before, after):
    def index(rows):
        result = {r['scenario_id']: r for r in rows}
        if not result or len(result) != len(rows):
            raise ValueError('Empty or duplicate scenario inventory')
        return result

    left, right = index(before), index(after)
    if left.keys() != right.keys():
        raise ValueError('Unmatched scenario inventory')
    groups = {'unchanged_output': [], 'changed_output': []}
    for sid in sorted(left):
        a, b = left[sid], right[sid]
        if any(a[k] != b[k] for k in ('request_sha256', 'questions', 'profile')):
            raise ValueError(f'{sid}: mismatched request or profile')
        name = ('unchanged_output' if a['answer_signature'] == b['answer_signature']
                else 'changed_output')
        groups[name].append((a, b))

    def stats(pairs):
        out = {'requests': len(pairs), 'scenario_ids': [a['scenario_id'] for a, _ in pairs]}
        for key in ('wall_ms', 'engine_ms'):
            values = [(a[key], b[key]) for a, b in pairs]
            if any(not math.isfinite(x) or x < 0 for pair in values for x in pair):
                raise ValueError('Invalid paired latency')
            ratios = [b/a for a, b in values if a > 0]
            out[key] = {'ratio_samples': len(ratios),
                        'after_over_before_p50': percentile(ratios, .5) if ratios else None,
                        'after_over_before_p95': percentile(ratios, .95) if ratios else None,
                        'zero_baseline_samples': len(values)-len(ratios)}
        return out

    return {name: stats(pairs) for name, pairs in groups.items()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('before', 'after', 'candidate', 'output'):
        parser.add_argument('--'+name, type=Path, required=True)
    args = parser.parse_args()
    if args.output.exists():
        raise ValueError('Refusing overwrite')
    binaries = {name: getattr(args, name).resolve() for name in ('before', 'after')}
    candidate = args.candidate.resolve()
    binary_hashes = {name: sha(path) for name, path in binaries.items()}
    if len(set(binary_hashes.values())) != 2:
        raise ValueError('Expected distinct executable identities')
    candidate_hash = sha(candidate)
    snapshot = source_snapshot()
    inventory = load_inventory('regression', MANIFESTS['regression'])
    request_hashes = {r['id']: sha(Path(r['path'])) for r in inventory}
    rows = {name: [] for name in binaries}
    for i, scenario in enumerate(inventory):
        order = ('before', 'after') if i % 2 == 0 else ('after', 'before')
        for name in order:
            row = measure(binaries[name], candidate, candidate_hash, scenario)
            if row['request_sha256'] != request_hashes[scenario['id']]:
                raise ValueError('Request changed during measurement')
            rows[name].append(row)
        if (i+1) % 10 == 0:
            print(f'paired requests {i+1}/{len(inventory)}', flush=True)
    if (sha(candidate) != candidate_hash or source_snapshot() != snapshot
            or any(sha(p) != binary_hashes[n] for n, p in binaries.items())
            or any(sha(Path(r['path'])) != request_hashes[r['id']] for r in inventory)):
        raise ValueError('Inputs changed during comparison')
    report = dict(development_only=True, formal_qualification=False,
                  promotion_eligible=False, candidate_sha256=candidate_hash,
                  executable_sha256=binary_hashes, source_snapshot_at_execution=snapshot,
                  summary={name: summarize(data) for name, data in rows.items()},
                  paired=paired_summary(rows['before'], rows['after']), observations=rows,
                  limitations=['Single sequential cold process per scenario per executable; no warm-cache or concurrent serving benchmark.',
                               'Executable hashes identify binaries, not their compiled source or optimization flags. Only compare like build profiles.',
                               'Identical output signatures do not imply correct answers; changed signatures include probability and citation changes.',
                               'Ratios are descriptive; no JEV comparison or production qualification.'])
    with args.output.open('x', encoding='utf8') as f:
        json.dump(report, f, indent=2)
        f.write('\n')
    print(json.dumps(report['paired'], indent=2))


if __name__ == '__main__':
    main()
