#!/usr/bin/env python3
"""Frozen developer-authored runtime controls, distinct from training corpora.

Gold for possession inventories is derived by explicit world enumeration;
the same world is queried via Choice and Score (paired, not independent).
External ANLI/ASSIN evaluation is separate. No project final sets are read.
"""
import argparse
import copy
import itertools
import json
import tempfile
from pathlib import Path

from v9_9_3_eval_mixed_typed_score_boolean_round38 import case, record
from v9_9_3_eval_decisions_research import research_binding, run_scenario, sha256_file
from v9_9_3_eval_policy_applicability_round34 import digest

DOMAINS = [
    ('ceramics', 'Kiln cart 7129', 'a refractory tray', 'a ceramic spacer'),
    ('postal', 'Mail cage 6638', 'a routing tag', 'a tamper seal'),
    ('acoustics', 'Sound booth 5817', 'a foam panel', 'a rubber mat'),
    ('horticulture', 'Seed cabinet 9482', 'a humidity card', 'a mesh screen'),
]


def inventory():
    rows=[]
    for domain,s,a,b in DOMAINS:
        # Four exhaustive worlds, with deliberately nonuniform score anchors.
        worlds=list(itertools.product((False,True),repeat=2))
        opts=[f'{s} has {a if x else "no "+a[2:]} and {b if y else "no "+b[2:]}' for x,y in worlds]
        values=[0,2,7,10]
        criteria={f'c{i}':v for i,v in enumerate(opts)}
        rubric=dict(min=0,max=10,levels=[dict(description=v,value=values[i]) for i,v in enumerate(opts)])
        scenarios=[]
        for i,(x,y) in enumerate(worlds):
            ra=record('a',f'{s} has {a if x else "no "+a[2:]}.')
            rb=record('b',f'{s} has {b if y else "no "+b[2:]}.')
            scenarios.extend([(f'direct{i}',[record('whole',opts[i]+'.')],i,('whole',),('whole',),False),
                              (f'split{i}',[ra,rb],i,(),('a','b'),False)])
        scenarios += [
            ('disjunctive_elimination',[record('either',f'{s} has {a} or {b}.'),record('b',f'{s} has no {b[2:]}.')],2,(),('either','b'),False),
            ('incomplete',[record('a',f'{s} has {a}.')],None,(),(),False),
            ('hypothesis',[record('a',f'{s} might have {a}.'),record('b',f'{s} has {b}.')],None,(),(),False),
            ('explicit_conflict',[record('a',f'{s} has {a}.'),record('opposed',f'{s} has no {a[2:]}.')],None,(),('a','opposed'),True),
            ('foreign',[record('a',f'{s} has {a}.'),record('b',f'{s} has {b}.',scope='foreign')],None,(),(),False),
            ('expired',[record('a',f'{s} has {a}.'),record('b',f'{s} has {b}.',scope='stale')],None,(),(),False),
        ]
        for name,facts,gold,support,premises,conflict in scenarios:
            for kind in ('choice','score'):
                expected=None if gold is None else (f'c{gold}' if kind=='choice' else values[gold])
                item=case(domain,kind+'_'+name,s,criteria if kind=='choice' else rubric,facts,expected,kind=kind,supporting=support,decisive=premises,conflict=conflict,rationale='World enumeration; no incomplete or conflicting world licenses a unique answer.')
                item['expected_joint_premises']=sorted(premises) if gold is not None and not support else []
                rows.append(item)
    # Portuguese factual modality, property and entity scope. Explicit truth
    # conditions are determined by the observation, not a learned model.
    for domain,s,p,n in [('archive','Armário 7271','está aberto','está fechado'),('laboratory','Sensor 8184','está ativo','está inativo')]:
        claim=f'O {s} {p}'
        for name,facts,gold,support,conflict in [
            ('true',[record('a',claim+'.')],True,('a',),False),
            ('false',[record('a',f'O {s} {n}.')],False,(),False),
            ('possible',[record('a',f'O {s} talvez {p}.')],None,(),False),
            ('conditional',[record('a',f'Se o {s} {p}, realizar uma inspeção.')],None,(),False),
            ('conflict',[record('a',claim+'.'),record('b',f'O {s} {n}.')],None,('a',),True),
            ('other',[record('a',claim+'.',scope='foreign')],None,(),False),
        ]:
            item=case(domain,name,s,{},facts,gold,kind='choice',supporting=support,decisive=support,conflict=conflict,rationale='Explicit Portuguese assertion or its opposite, with modality and subject controls.')
            item['request']['questions']['choice']={'type':'noul','proposition':claim}
            item['request'].pop('decisionPrompt',None)
            if gold is False:item['gold_polarity']['a']='contradicting';item['decisive']=['a']
            if conflict:item['gold_polarity']['b']='contradicting';item['decisive']=['a','b']
            item['expected_joint_premises']=[];rows.append(item)
    return rows


def evaluate(rows,binary,model):
    bs,ms=sha256_file(binary),sha256_file(model);out=[]
    with tempfile.TemporaryDirectory() as tmp:
        for row in rows:
            p=Path(tmp)/'request.json';p.write_text(json.dumps(row['request'],ensure_ascii=False),encoding='utf-8')
            r=run_scenario(binary,{'id':row['id'],'path':p},model)
            if not r['ok']:raise ValueError(r['error'])
            response=r['response'];ok,why=research_binding(response,ms,row['request']['questions'])
            if not ok:raise ValueError(why)
            a=response['answers']['choice']; actual=a.get('answer');gold=row['gold_answer'];status=a['status']
            correct=(actual==gold and status=='resolved') if gold is not None else actual is None and status!='resolved'
            src={e['id']:e['excerpt'] for e in row['request']['evidence']};cits=a.get('citations',[])+a.get('contradicting_citations',[])
            grounded=all(c['evidence_id'] in src and c['matched_excerpt'] in src[c['evidence_id']] and c['sha256']==digest(src[c['evidence_id']]) for c in cits)
            polarities={c['evidence_id']:c['polarity'] for c in cits}
            valid={i for i,p in polarities.items() if row['gold_polarity'].get(i)==p}
            proof=a.get('option_proof') or {};premises=sorted(c['evidence_id'] for c in proof.get('premises',[]))
            out.append(dict(id=row['id'],primitive=row['request']['questions']['choice']['type'],correct=correct,answer=actual,status=status,grounded=grounded,correct_polarity_ids=sorted(valid),incorrect_polarity_ids=sorted(set(polarities)-valid),decisive=sorted(set(row['decisive'])&valid),expected_joint_premises=row['expected_joint_premises'],joint_premises=premises,proof_correct=premises==row['expected_joint_premises'],explicit_conflict=status=='conflicting_evidence',gold_conflict=row['gold_conflict'],excluded=sorted(set(row['excluded'])&set(polarities)),action_authorized=a['action_authorized'],raw=a))
    assert sha256_file(binary)==bs and sha256_file(model)==ms
    return dict(binary_sha256=bs,model_sha256=ms,rows=out)


def main():
    p=argparse.ArgumentParser();p.add_argument('--inventory',type=Path,required=True);p.add_argument('--freeze',action='store_true');p.add_argument('--expected');p.add_argument('--before',type=Path);p.add_argument('--after',type=Path);p.add_argument('--model',type=Path);p.add_argument('--output',type=Path);a=p.parse_args()
    if a.freeze:
        with a.inventory.open('x',encoding='utf-8',newline='\n') as f:json.dump(inventory(),f,ensure_ascii=False,sort_keys=True)
        print('frozen',len(inventory()),sha256_file(a.inventory));return
    if sha256_file(a.inventory)!=a.expected:raise ValueError('Inventory identity mismatch')
    rows=json.loads(a.inventory.read_bytes());before=evaluate(rows,a.before,a.model);after=evaluate(rows,a.after,a.model)
    def summarize(x):
        r=x['rows'];return {k:dict(n=len(g),correct=sum(y['correct'] for y in g),grounded=sum(y['grounded'] for y in g),decisive=sum(len(y['decisive']) for y in g),joint_correct=sum(y['proof_correct'] and bool(y['expected_joint_premises']) for y in g),joint_expected=sum(bool(y['expected_joint_premises']) for y in g),false_conflicts=sum(y['explicit_conflict'] and not y['gold_conflict'] for y in g),authorized=sum(y['action_authorized'] for y in g)) for k in ('noul','choice','score') for g in [[y for y in r if y['primitive']==k]]}
    report=dict(inventory_sha256=a.expected,development_only=True,independently_human_reviewed=False,before=before,after=after,summary_before=summarize(before),summary_after=summarize(after),regressed=[b['id'] for b,c in zip(before['rows'],after['rows']) if b['correct'] and not c['correct']],recovered=[b['id'] for b,c in zip(before['rows'],after['rows']) if not b['correct'] and c['correct']])
    with a.output.open('x',encoding='utf-8',newline='\n') as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print({k:v for k,v in report.items() if k not in ('before','after')})


if __name__=='__main__':main()
