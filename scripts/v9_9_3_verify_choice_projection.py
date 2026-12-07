#!/usr/bin/env python3
"""Verify task isolation using paired, source-bound C50 research reports."""
import argparse
import hashlib
import json
from pathlib import Path

from v9_9_3_eval_candidate_frontier import observations


NONCHOICE_GATES=('G06','G07','G08','G09','G10','R06','R07','R08')


def nonchoice_parity(before,after):
    a,b=before['observations'],after['observations']
    ids={r['id'] for r in a['D01'] if r['primitive']!='choice'}
    if ids!={r['id'] for r in b['D01'] if r['primitive']!='choice'}:raise ValueError('Nonchoice inventory mismatch')
    result={}
    for gate in ('D01','D02','D03','D04','D08','D09'):
        def select(rows):
            subset=[r for r in rows if (r['question_id'] if gate in ('D02','D04') else r['id']) in ids]
            by_id={r['id']:r for r in subset}
            if len(by_id)!=len(subset):raise ValueError('Duplicate decision observation')
            return by_id
        x,y=select(a[gate]),select(b[gate]);changed=sorted(i for i in set(x)|set(y) if x.get(i)!=y.get(i))
        result[gate]=dict(before_rows=len(x),after_rows=len(y),changed_ids=changed,exact_parity=not changed)
    return result


def compare(frontier,base,candidate):
    if frontier.get('development_only') is not True or frontier.get('formal_qualification') is not False:raise ValueError('Expected research frontier')
    if not all(r.get('development_only') is True and r.get('formal_qualification',False) is False and r.get('stage')=='decisions_research_evaluation' and r.get('candidate_binding')=='verified' for r in (base,candidate)):raise ValueError('Expected bound Decisions research reports')
    source=frontier['source_snapshot_sha256']
    if source!=base['source_snapshot_at_execution'] or source!=candidate['source_snapshot_at_execution']:raise ValueError('Source mismatch')
    if base['executable']['sha256']!=candidate['executable']['sha256']:raise ValueError('Decisions executable mismatch')
    if any(frontier[k]['provenance']['model_sha256']!=r['candidate']['sha256'] for k,r in [('base',base),('candidate',candidate)]):raise ValueError('Candidate mismatch')
    a,b=[r['partitions']['regression'] for r in (base,candidate)]
    if not a['candidate_binding_verified'] or not b['candidate_binding_verified']:raise ValueError('Unbound candidate')
    x,y=observations(frontier['base']),observations(frontier['candidate']);global_parity={}
    for gate in NONCHOICE_GATES:
        before={r['id']:r for r in x[gate]};after={r['id']:r for r in y[gate]};changed=sorted(i for i in set(before)|set(after) if before.get(i)!=after.get(i))
        global_parity[gate]=dict(before_rows=len(before),after_rows=len(after),changed_ids=changed,exact_parity=not changed)
    decisions=nonchoice_parity(a,b)
    return dict(global_nonchoice_observations=global_parity,decisions_nonchoice_observations=decisions,all_nonchoice_observations_equal=all(r['exact_parity'] for r in [*global_parity.values(),*decisions.values()]))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('frontier','base','candidate','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    raw={k:getattr(a,k).read_bytes() for k in ('frontier','base','candidate')}
    result=compare(*(json.loads(raw[k]) for k in ('frontier','base','candidate')))
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256={k:hashlib.sha256(v).hexdigest() for k,v in raw.items()},**result,limitations=['Equality is restricted to the measured raw observations; not proof of universal noninterference or latency parity.','Choice ranking changes the probability-dependent acceptance features and winner identity.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(result,indent=2))


if __name__=='__main__':main()
