"""Replay reusable input arenas against pinned scalar and pool predecessors."""
import argparse
import json
import re
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
import v9_9_3_assin2_pool_replay as pool
from v9_9_3_verify_paired_benchmark import strict_json


def verify_report(raw, predecessor_raw, sequential_raw, parallel_raw):
    report = strict_json(raw)
    predecessor = strict_json(predecessor_raw)
    result = pool.verify_report(raw, sequential_raw, parallel_raw)
    pool.verify_report(predecessor_raw, sequential_raw, parallel_raw)
    if (report.get('arena_predecessor_sha256') != sha(predecessor_raw)
            or report.get('input_representation') != 'reusable-utf8-arena'
            or report.get('max_retained_input_text_bytes_per_worker') != 65536
            or type(report.get('max_retained_input_text_bytes_per_worker')) is not int
            or report['binary_sha256'] == predecessor['binary_sha256']
            or report['variants'] != predecessor['variants']):
        raise ValueError('arena predecessor mismatch')
    if report.get('replay_script_sha256') != predecessor['script_sha256']:
        raise ValueError('replay script identity mismatch')
    if not isinstance(report.get('script_sha256'), str) or not re.fullmatch(r'[0-9a-f]{64}', report['script_sha256']):
        raise ValueError('invalid arena script digest')
    return result


def run(binary, reference):
    audit = ROOT/'data/audit/v9/v9.9.3'
    paths = [audit/name for name in ('assin2-pool-replay-v1.json', 'assin2-batch-replay-v1.json', 'assin2-parallel-batch-replay-v1.json')]
    snapshots = [p.read_bytes() for p in paths]
    predecessor = strict_json(snapshots[0])
    replay_script = Path(pool.__file__)
    replay_bytes = replay_script.read_bytes()
    if sha(replay_bytes) != predecessor['script_sha256']:
        raise ValueError('replay script drift')
    report = pool.run(binary, reference)
    if report['script_sha256'] != sha(replay_bytes) or replay_script.read_bytes() != replay_bytes:
        raise ValueError('replay script drift')
    if any(p.read_bytes() != raw for p, raw in zip(paths, snapshots)):
        raise ValueError('predecessor drift')
    report.update(input_representation='reusable-utf8-arena', max_retained_input_text_bytes_per_worker=65536,
                  arena_predecessor_sha256=sha(snapshots[0]), replay_script_sha256=sha(replay_bytes),
                  script_sha256=sha(Path(__file__).read_bytes()))
    raw = (json.dumps(report, indent=2, sort_keys=True, allow_nan=False)+'\n').encode('utf8')
    result = verify_report(raw, *snapshots)
    return raw, result


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('binary','reference','out'):
        parser.add_argument('--'+name, type=Path, required=True)
    args = parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    raw, result = run(args.binary, args.reference)
    with args.out.open('xb') as stream: stream.write(raw)
    print(json.dumps(result, sort_keys=True))
