#!/usr/bin/env python3
"""Interleaved native warm inference across four preserved runtime snapshots."""
import argparse
import json
from pathlib import Path

from v9_9_3_eval_warm_round41 import execute, requests, sha, summarize


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('r41b', 'r43b', 'r44a', 'r45a', 'artifact', 'inventory', 'output'):
        parser.add_argument('--'+name, type=Path, required=True)
    parser.add_argument('--warmup', type=int, default=4)
    parser.add_argument('--passes', type=int, default=10)
    args = parser.parse_args()
    binaries = {name: getattr(args, name).resolve() for name in ('r41b','r43b','r44a','r45a')}
    hashes = {name: sha(path) for name, path in binaries.items()}
    assert len(set(hashes.values())) == 4
    assert sha(args.inventory) == 'fb617772a542f2c9f722bcbb5bcdfc3eda3f9791a9cc3b7fb30e9b98675605d7'
    data = json.loads(args.inventory.read_bytes())
    # No gold is passed to any executable. Select a fixed stride for a mixed
    # workload and retain every original round-41 request.
    long = [dict(id='doc-'+r['id'], primitive=next(iter(r['request']['questions'].values()))['type'], request=r['request']) for r in data[::3]]
    workloads = {'original': requests(), 'document': long}
    names = list(binaries)
    # Balanced Latin-square order: every runtime occurs once in each position.
    order = [[names[i] for i in indices] for indices in ((0,1,3,2),(1,2,0,3),(2,3,1,0),(3,0,2,1))]
    report = dict(development_only=True, formal_qualification=False, order=order,
                  candidate_sha256=sha(args.artifact), harness_sha256=sha(Path(__file__)),
                  inventory_sha256=sha(args.inventory), workloads={})
    for workload, rows in workloads.items():
        corpus = args.output.with_suffix('.'+workload+'.requests.json')
        with corpus.open('x', encoding='utf-8', newline='\n') as f:
            json.dump(rows, f, ensure_ascii=False, sort_keys=True)
        runs = {name: [] for name in names}
        for block in order:
            for name in block:
                result = execute(binaries[name], args.artifact.resolve(), corpus.resolve(), args.warmup, args.passes)
                assert result['executable_sha256'] == hashes[name]
                runs[name].append(result)
        summary = {name: summarize(items) for name, items in runs.items()}
        report['workloads'][workload] = dict(request_sha256=sha(corpus), runs=runs, summary=summary)
        print(workload, json.dumps({k:{x:y for x,y in v.items() if x!='answer_hashes'} for k,v in summary.items()}), flush=True)
    with args.output.open('x', encoding='utf-8', newline='\n') as f:
        json.dump(report, f, indent=2, allow_nan=False)
        f.write('\n')


if __name__ == '__main__':
    main()
