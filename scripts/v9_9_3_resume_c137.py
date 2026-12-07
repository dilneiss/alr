"""Resume the C133/C134 research work after the C132 engineering envelope closes.

No acceptance promotion, source mutation, automatic retries or evidence overwrite.
Run from a fresh terminal after the retained-session issue is resolved.
"""
from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SNAPSHOT = '880b85e2218e7d2b5db6b829dc7ea75174b16d0f41c67cd39069b76a3226ef0f'
STAGE = ROOT / 'target/c131-staged-evidence'
OLD_LOGS = STAGE / 'logs/engineering-run-xhjq3ie8'
CHECKS = ('fmt', 'clippy', 'tests', 'minimal_profile', 'cpu_only', 'regression')
SPLIT = ROOT / 'target/c133-inner-split'
WORK = ROOT / 'target/c134-contextual-anchors'
REPORT = ROOT / 'data/audit/v9/v9.9.3/contextual-anchors-c134.json'
LINT_FILE = 'tests/phase20_cctv_surveillance_tests.rs'
LINT_BEFORE = b'for pixel in alpha.data.chunks_exact_mut(4) {'
LINT_AFTER = b'for pixel in alpha.data.as_chunks_mut::<4>().0 {'


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def historical_snapshot_with_lint_reversed(root):
    """Reconstruct the historical identity in memory, without modifying files.

    Match the registered source snapshot scope/order exactly. Permit only the
    C138 lint correction, never arbitrary source changes or old gate credit.
    """
    h = hashlib.sha256()
    paths = [root / 'Cargo.toml', root / 'Cargo.lock']
    for base in ('crates', 'tests'):
        paths.extend(sorted((root / base).rglob('*.rs')))
    found = False
    for path in paths:
        rel = path.relative_to(root).as_posix()
        data = path.read_bytes()
        if rel == LINT_FILE:
            require(data.count(LINT_AFTER) == 1 and LINT_BEFORE not in data,
                    'unexpected CCTV lint correction')
            data = data.replace(LINT_AFTER, LINT_BEFORE, 1)
            found = True
        h.update(rel.encode())
        h.update(b'\0')
        h.update(data)
        h.update(b'\0')
    require(found, 'missing CCTV lint file')
    return h.hexdigest()


def verify_closed(stage, logs, snapshot, rules, root):
    """Read-only check: the final envelope must reference all six actual logs."""
    require(set(rules) == set(CHECKS), 'unexpected engineering contract')
    require(all((logs / f'engineering-{name}.log').is_file() for name in CHECKS),
            'previous engineering run is incomplete; do not start new workload')
    baseline_path, regression_path = stage / 'baseline.json', stage / 'regression.json'
    baseline = json.loads(baseline_path.read_text(encoding='utf8'))
    regression = json.loads(regression_path.read_text(encoding='utf8'))
    require(baseline.get('source_snapshot', {}).get('sha256') == snapshot, 'historical snapshot mismatch')
    require(baseline.get('inventory', {}).get('regression.json') == sha(regression_path), 'engineering envelope not closed')
    require(regression.get('provenance') == baseline.get('artifacts'), 'provenance mismatch')
    records = regression.get('engineering_checks', {})
    require(set(records) == set(CHECKS), 'incomplete engineering records')
    result = {}
    for name in CHECKS:
        path = logs / f'engineering-{name}.log'
        record = records[name]
        require(record['command'] == rules[name], f'command mismatch: {name}')
        require(record['log']['path'] == path.relative_to(root).as_posix(), f'log path mismatch: {name}')
        require(record['log']['sha256'] == sha(path), f'log hash mismatch: {name}')
        code = record['exit_code']
        require(type(code) is int, f'invalid exit code: {name}')
        with path.open(encoding='utf8') as f:
            header = [f.readline().rstrip('\n') for _ in range(3)]
        require(header == [f"$ {' '.join(rules[name])}", f'exit_code={code}', f'source_snapshot_sha256={snapshot}'], f'log header mismatch: {name}')
        result[name] = code
    return result


def run_step(name, args, directory):
    path = directory / (name + '.log')
    with path.open('x', encoding='utf8') as out:
        out.write('$ ' + json.dumps(args, ensure_ascii=False) + '\n')
        out.flush()
        result = subprocess.run(args, cwd=ROOT, stdout=out, stderr=subprocess.STDOUT,
                                text=True, encoding='utf8', errors='replace')
        out.write(f'\nexit_code={result.returncode}\n')
    print(f'{name}: exit {result.returncode}; {path.relative_to(ROOT)}', flush=True)
    require(result.returncode == 0, f'{name} failed; retain log and investigate')


def main():
    from v9_9_3_build_evidence import source_snapshot
    from verify_v9_9_3_acceptance import COMMAND_RULES

    previous = verify_closed(STAGE, OLD_LOGS, SNAPSHOT, COMMAND_RULES, ROOT)
    current = source_snapshot()
    if current != SNAPSHOT:
        require(historical_snapshot_with_lint_reversed(ROOT) == SNAPSHOT,
                'source changed beyond C138 lint fix; replan qualification')
    print('Current development source:', current, flush=True)
    print('Historical engineering exits:', json.dumps(previous), flush=True)
    require(not WORK.exists() and not REPORT.exists(), 'existing or partial screen; inspect manually, do not overwrite')
    if SPLIT.exists():
        require(all((SPLIT / name).is_file() for name in ('manifest.json', 'inner-fit.json', 'inner-selection.json')), 'partial split; inspect manually')
    # A uniquely named log directory preserves each attempted execution.
    directory = Path(tempfile.mkdtemp(prefix='c137-resume-', dir=ROOT / 'target'))
    py = sys.executable
    run_step('resume-tests', [py, '-m', 'unittest', 'discover', '-s', 'tests', '-p', 'test_v9_9_3_resume_c137.py', '-v'], directory)
    run_step('split-tests', [py, '-m', 'unittest', 'discover', '-s', 'tests', '-p', 'test_v9_9_3_inner_split_c133.py', '-v'], directory)
    run_step('anchor-tests', [py, '-m', 'unittest', 'discover', '-s', 'tests', '-p', 'test_v9_9_3_contextual_anchors_c134.py', '-v'], directory)
    require(source_snapshot() == current, 'source drift after focused tests')
    if not SPLIT.exists():
        run_step('split', [py, 'scripts/v9_9_3_inner_split_c133.py', '--out-dir', str(SPLIT)], directory)
    run_step('anchors', [py, '-u', 'scripts/v9_9_3_contextual_anchors_c134.py', '--split', str(SPLIT), '--work', str(WORK), '--out', str(REPORT)], directory)
    require(source_snapshot() == current, 'source drift after screen')
    report = json.loads(REPORT.read_text(encoding='utf8'))
    require(report.get('source_snapshot') == current and report.get('development_only') is True and report.get('formal_qualification') is False and report.get('promotion_eligible') is False, 'unexpected screen disposition')
    print('Development screen finished:', json.dumps(report['decision']), flush=True)
    print('Historical engineering results remain historical; fresh qualification required. No promotion.', flush=True)


if __name__ == '__main__':
    main()
