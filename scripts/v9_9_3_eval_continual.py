#!/usr/bin/env python3
"""Run candidate-bound continual development evaluation without changing frozen reports.

An unchanged base model without promoted adapters cannot satisfy a learning or
forgetting gate. Report that case as blocked, even if the decision streams match.
The output is research evidence, not a replacement for a qualification manifest.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import time
from pathlib import Path

from verify_v9_9_3_acceptance import measure, stream_digest
from v9_9_3_build_evidence import source_snapshot

ROOT = Path(__file__).resolve().parents[1]


def digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open('rb') as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b''):
            h.update(chunk)
    return h.hexdigest()


def pair_cases(suite: str, before: dict, after: dict) -> list[dict]:
    def index(view):
        rows = view['cases']
        result = {r['id']: r for r in rows}
        if not rows or len(result) != len(rows):
            raise ValueError('Empty or duplicate case inventory')
        return result
    pre, post = index(before), index(after)
    if pre.keys() != post.keys():
        raise ValueError(f'{suite}: case inventory changed')
    rows = []
    for item_id, a in pre.items():
        b = post[item_id]
        if a['gold'] != b['gold'] or a['text_sha256'] != b['text_sha256']:
            raise ValueError(f'{suite}: gold/input changed')
        rows.append({'id': f'{suite}/{item_id}', 'suite': suite,
                     'text_sha256': a['text_sha256'], 'gold': a['gold'],
                     'pre_prediction': a['prediction'], 'pre_resolved': a['resolved'],
                     'post_prediction': b['prediction'], 'post_resolved': b['resolved']})
    return rows


def extract_evidence(raw: dict) -> dict:
    forgetting, cl = raw['forgetting'], raw['continual']['persistence_and_governance']
    stages = [('A_to_B', 'domain_a_after_a', 'domain_a_after_b'),
              ('A_to_C', 'domain_a_after_a', 'domain_a_after_c'),
              ('B_to_C', 'domain_b_after_b', 'domain_b_after_c'),
              ('prior_after_C', 'prior_initial', 'prior_after_c'),
              ('prior_after_restart', 'prior_before_restart', 'prior_after_restart')]
    rows = [r for name, pre, post in stages for r in pair_cases(name, forgetting[pre], forgetting[post])]
    promoted = {key: forgetting[key].get('adapter_active') is True for key in
                ('domain_a_after_a', 'domain_b_after_b', 'domain_c_after_c')}
    before = cl['restart_cases_before']
    after = cl['restart_cases_after']
    def bind(stream):
        if not stream or len({r['id'] for r in stream}) != len(stream):
            raise ValueError('Empty or duplicate restart stream')
        return [{**r, 'artifact_identity': raw['candidate_sha256']} for r in stream]
    before, after = bind(before), bind(after)
    if [(r['id'], r['text_sha256']) for r in before] != [(r['id'], r['text_sha256']) for r in after]:
        raise ValueError('Restart input inventory changed')
    restart = {'id': 'clinc_unseen_restart', 'before': before, 'after': after,
               'before_digest': stream_digest(before), 'after_digest': stream_digest(after)}
    g12 = measure('G12', rows, {})
    g13 = measure('G13', [restart], {'provenance': {'candidate': {'sha256': raw['candidate_sha256']}}})
    # If learning never activated, retention of the base alone is not evidence
    # of retention of learned behavior. Do not promote the diagnostic as a gate.
    g12_eligible = all(promoted.values())
    g13_eligible = cl.get('restart_active_adapter_before') is True and cl.get('restart_active_adapter_after') is True
    return {'observations': {'G12': rows, 'G13': [restart]},
            'promotion_observed': promoted, 'restart_active_adapter': g13_eligible,
            'diagnostics': {'forgetting_max_drop': g12, 'restart_exact': g13,
                            'paired_cases': len(rows), 'restart_decisions': len(before)},
            'eligible_for_qualification_review': {'G12': g12_eligible, 'G13': g13_eligible}}


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--candidate', type=Path, required=True)
    ap.add_argument('--binary', type=Path, required=True)
    ap.add_argument('--out', type=Path, required=True)
    ap.add_argument('--workers', type=int, default=12)
    ap.add_argument('--require-compiled-source', action='store_true', help='Require the evaluator to attest the exact current source snapshot')
    ap.add_argument('--capture-log', type=Path, help='Record an uncached source-bound continual capture for isolated review')
    args = ap.parse_args()
    if args.out.exists():
        raise SystemExit('Refusing to overwrite existing evidence')
    candidate, binary = args.candidate.resolve(), args.binary.resolve()
    c_sha, b_sha, source = digest(candidate), digest(binary), source_snapshot()
    cmd = [str(binary), '--eval-model', str(candidate), '--continual-only', '--workers', str(args.workers)]
    if args.capture_log:
        from v9_9_3_continual_inventory_c96 import INPUTS, validate_raw
        if args.capture_log.exists() or not args.require_compiled_source or not 1 <= args.workers <= 32:
            raise SystemExit('Capture requires a new log, compiled-source check and valid worker count')
        dataset_pins = {p: digest(ROOT / p) for p in sorted(INPUTS)}
        cmd = [str(binary), '--eval-model', str(candidate), '--continual-only', '--no-cache', '--workers', str(args.workers)]
    started = time.perf_counter()
    proc = subprocess.run(cmd, cwd=ROOT, capture_output=True, encoding='utf-8', errors='strict', timeout=1800)
    if args.capture_log:
        args.capture_log.parent.mkdir(parents=True, exist_ok=True)
        with args.capture_log.open('x', encoding='utf-8') as stream:
            stream.write(json.dumps({'argv': cmd, 'exit_code': proc.returncode, 'source_snapshot_sha256': source}) + '\n')
            stream.write(proc.stdout + '\n--- stderr ---\n' + proc.stderr)
    if proc.returncode:
        raise SystemExit(f'Continual evaluator failed: {proc.returncode}; {proc.stderr[-500:]}')
    lines = [line.removeprefix('CONTINUAL_MODEL_JSON ') for line in proc.stdout.splitlines() if line.startswith('CONTINUAL_MODEL_JSON ')]
    if len(lines) != 1:
        raise SystemExit('Expected exactly one continual evaluation record')
    raw = json.loads(lines[0])
    if (raw['candidate_sha256'] != c_sha or raw['executable_sha256'] != b_sha
            or digest(candidate) != c_sha or digest(binary) != b_sha or source_snapshot() != source):
        raise SystemExit('Candidate/executable/source identity changed')
    if args.require_compiled_source and raw.get('source_snapshot') != source:
        raise SystemExit('Compiled evaluator source snapshot does not match current source')
    result = extract_evidence(raw)
    if args.capture_log:
        if any(digest(ROOT / p) != h for p, h in dataset_pins.items()):
            raise SystemExit('Continual dataset changed during evaluation')
        result = validate_raw(ROOT, raw)
        result.update(dataset_sha256=dataset_pins, argv=cmd, process_log_sha256=digest(args.capture_log))
    result.update({'schema': 1, 'round': 'v9.9.3', 'stage': 'research_only',
                   'candidate': {'path': candidate.relative_to(ROOT).as_posix(), 'sha256': c_sha},
                   'executable': {'path': binary.relative_to(ROOT).as_posix(), 'sha256': b_sha},
                   'source_snapshot_at_execution': source,
                   'compiled_source_snapshot': raw.get('source_snapshot'),
                   'exit_code': proc.returncode, 'wall_seconds': time.perf_counter() - started,
                   'raw_runtime_report': raw, 'qualification_complete': False})
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open('x', encoding='utf-8') as fh:
        json.dump(result, fh, indent=1, ensure_ascii=False, allow_nan=False)
        fh.write('\n')
    print(json.dumps({k: result[k] for k in ('promotion_observed', 'diagnostics', 'eligible_for_qualification_review', 'wall_seconds')}))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
