#!/usr/bin/env python3
"""Post-hoc ordinal diagnostics. Never substitute these metrics for D01."""
import argparse
import hashlib
import json
import math
from collections import defaultdict
from pathlib import Path


def summarize(rows):
    accepted=[r for r in rows if r['accepted']]
    mean=lambda key:sum(r[key] for r in accepted)/len(accepted) if accepted else None
    return dict(questions=len(rows),accepted=len(accepted),exact_correct=sum(r['exact_correct'] for r in rows),modal_correct=sum(r['modal_correct'] for r in accepted),accepted_mae=mean('absolute_error'),accepted_rps=mean('ranked_probability_score'),accepted_nll=mean('negative_log_likelihood'),modal_correct_but_exact_wrong=sum(r['modal_correct'] and not r['exact_correct'] for r in accepted),expectation_within_0_1=sum(r['absolute_error']<=.1 for r in accepted))


def analyze(partition):
    if not partition['candidate_binding_verified']:raise ValueError('Unverified candidate binding')
    answers=[r for r in partition['observations']['D01'] if r['primitive']=='score']
    traces=partition['observations']['D08'];by_id={r['id']:r for r in traces}
    if len(by_id)!=len(traces) or len({r['id'] for r in answers})!=len(answers):raise ValueError('Duplicate observation')
    rows=[]
    for r in answers:
        trace=by_id[r['id']];gold=r['gold_answer'];p=trace['reported_probabilities'];accepted=r['answer'] is not None
        row=dict(id=r['id'],question_id=r['question_id'],gold=gold,answer=r['answer'],accepted=accepted,exact_correct=r['correct'])
        if trace['raw_probabilities']!=p or trace['reported_status']!=r['status']:raise ValueError('Probability or status drift')
        if accepted:
            if type(gold) is not int or set(p)!=set(map(str,range(len(p)))) or len(p)<2 or not 0<=gold<len(p):raise ValueError('Expected uniform integer rubric')
            v=[p[str(i)] for i in range(len(p))];total=sum(v)
            if not all(math.isfinite(x) and 0<=x<=1 for x in v) or abs(total-1)>1e-5:raise ValueError('Invalid distribution')
            v=[x/total for x in v];expected=sum(i*x for i,x in enumerate(v))
            if abs(expected-r['answer'])>.00055:raise ValueError('Answer does not match uniform expectation')
            modal=max(range(len(v)),key=v.__getitem__);unique=v.count(v[modal])==1
            cumulative=0.;rps=0.
            for i,x in enumerate(v[:-1]):
                cumulative+=x;rps+=(cumulative-float(i>=gold))**2
            row.update(modal=modal if unique else None,modal_correct=unique and modal==gold,absolute_error=abs(r['answer']-gold),ranked_probability_score=rps/(len(v)-1),negative_log_likelihood=-math.log(max(v[gold],1e-15)))
        rows.append(row)
    by_family=defaultdict(list)
    for r in rows:by_family[r['question_id']].append(r)
    return dict(summary=summarize(rows),by_family={k:summarize(v) for k,v in sorted(by_family.items())},observations=rows)


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--before',type=Path,required=True);p.add_argument('--after',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    raw=[f.read_bytes() for f in (a.before,a.after)];reports=[json.loads(x) for x in raw];b,c=[analyze(r['partitions']['regression']) for r in reports]
    if [(r['id'],r['gold']) for r in b['observations']]!=[(r['id'],r['gold']) for r in c['observations']]:raise ValueError('Inventory mismatch')
    result=dict(development_only=True,formal_qualification=False,diagnostic_only=True,before_sha256=hashlib.sha256(raw[0]).hexdigest(),after_sha256=hashlib.sha256(raw[1]).hexdigest(),before=b,after=c,limitations=['Uniform integer-level rubrics only. Accepted-only metrics exclude abstentions and must be interpreted with coverage.','Published probabilities are rounded; diagnostic RPS and NLL use normalized reported values.','D01 exact answer matching remains unchanged. Modal and tolerance metrics are supplementary, not qualification.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(result,f,indent=2);f.write('\n')
    print('before',b['summary']);print('after',c['summary'])


if __name__=='__main__':main()
