#!/usr/bin/env python3
"""Compare an optimized request-scoped cache against the previous executable.

Reuse the exact frozen workload bytes and interleave process order. The
ordinary binaries are not instrumented; stage profiling is separate.
"""
import argparse
import json
from pathlib import Path

from v9_9_3_eval_warm_round41 import execute, sha, summarize


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('before','after','artifact','previous','output'):
        parser.add_argument('--'+name, type=Path, required=True)
    args=parser.parse_args()
    previous=json.loads(args.previous.read_bytes())
    binaries={'before':args.before.resolve(),'after':args.after.resolve()}
    identities={key:sha(value) for key,value in binaries.items()}
    assert identities['before'] != identities['after']
    assert previous['candidate_sha256']==sha(args.artifact)
    report=dict(development_only=True,formal_qualification=False,order='ABBA BAAB',artifact_sha256=sha(args.artifact),previous_sha256=sha(args.previous),harness_sha256=sha(Path(__file__)),workloads={})
    for workload in ('original','document'):
        corpus=args.previous.with_suffix('.'+workload+'.requests.json').resolve()
        assert sha(corpus)==previous['workloads'][workload]['request_sha256']
        runs={key:[] for key in binaries}
        for key in ('before','after','after','before','after','before','before','after'):
            result=execute(binaries[key],args.artifact.resolve(),corpus,4,10)
            assert result['executable_sha256']==identities[key]
            runs[key].append(result)
        summary={key:summarize(value) for key,value in runs.items()}
        changed=[key for key,value in summary['before']['answer_hashes'].items() if summary['after']['answer_hashes'][key]!=value]
        report['workloads'][workload]=dict(request_sha256=sha(corpus),runs=runs,summary=summary,changed_answer_hashes=changed)
        print(workload,json.dumps({key:{k:v for k,v in s.items() if k!='answer_hashes'} for key,s in summary.items()}), 'changed:', changed,flush=True)
    with args.output.open('x',encoding='utf-8',newline='\n') as out:
        json.dump(report,out,indent=2,allow_nan=False)
        out.write('\n')


if __name__=='__main__':
    main()
