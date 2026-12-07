#!/usr/bin/env python3
"""C59: counterfactual evidence coverage ceiling, not a trainable candidate.

Use authored development labels only to isolate retrieval and polarity errors
in the captured C58 record ledger. No thresholds are fit, no runtime uses
oracle labels, and neither counterfactual is a qualified system.
"""
import argparse
import collections
import json
from pathlib import Path

from v9_9_3_eval_evidence_coverage import cases, expected_record
from v9_9_3_eval_guarded_choice import sha
from v9_9_3_reconstruct_kit_choice import fingerprint


BITS={'true':(True,False),'false':(False,True),'unknown':(False,False),'conflicting':(True,True)}
STATE={v:k for k,v in BITS.items()}


def compose(condition, atoms):
    op=condition['op']
    if op=='atom':return BITS[atoms[condition['proposition']]]
    if op=='not':
        s,r=compose(condition['term'],atoms);return r,s
    terms=[compose(t,atoms) for t in condition['terms']]
    if op=='all':return all(s for s,_ in terms),any(r for _,r in terms)
    if op=='any':return any(s for s,_ in terms),all(r for _,r in terms)
    raise ValueError('Unsupported condition operator')


def choice(atoms, alternatives):
    states={k:STATE[compose(v,atoms)] for k,v in alternatives.items()}
    if 'conflicting' in atoms.values():return None
    applicable=[k for k,v in states.items() if v=='true']
    return applicable[0] if len(applicable)==1 and all(v=='false' for k,v in states.items() if k!=applicable[0]) else None


def aggregate(votes):
    return {p:STATE[(any(BITS[v][0] for v in rows),any(BITS[v][1] for v in rows))] for p,rows in votes.items()}


def diagnose_case(row, captured, records):
    out=captured['outcome'];eligible=set(out['outcome']['eligible_ids']);excluded=set(out['outcome']['excluded']);
    inventory={e['id'] for e in row['request']['evidence']}
    if eligible&excluded or eligible|excluded!=inventory or {r['evidence_id'] for r in records}!=eligible or len(records)!=len(eligible):raise ValueError('Record ledger mismatch')
    props=sorted(row['expected_atoms']);traces={p:{v['evidence_id']:v for v in vs} for p,vs in out['votes'].items()}
    if set(traces)!=set(props) or any(set(v)!=eligible for v in traces.values()):raise ValueError('Vote ledger mismatch')
    modes=('recorded_votes','oracle_relevance','oracle_polarity_on_retrieved','oracle_both')
    votes={mode:{p:[] for p in props} for mode in modes};details=[]
    for r in records:
        ident=r['evidence_id'];p,gold=expected_record(row,ident);assigned=r['assigned_premise'];actual={k:traces[k][ident]['state'] for k in props}
        if assigned is not None and assigned not in props:raise ValueError('Unknown assigned premise')
        for k,v in actual.items():votes['recorded_votes'][k].append(v)
        if p is not None:
            votes['oracle_relevance'][p].append(actual[p])
            votes['oracle_both'][p].append(gold)
            if assigned==p:votes['oracle_polarity_on_retrieved'][p].append(gold)
        details.append(dict(evidence_id=ident,expected_premise=p,expected_polarity=gold,retrieved_premise=assigned,coverage_state=r['state'],actual_polarity=actual.get(p),wrong_target=assigned is not None and assigned!=p,missed_relevant=p is not None and assigned!=p,polarity_error=p is not None and actual[p]!=gold))
    states={m:aggregate(v) for m,v in votes.items()}
    if states['recorded_votes']!={p:a['state'] for p,a in out['outcome']['atoms'].items()}:raise ValueError('Captured atom aggregation mismatch')
    # This identity checks the oracle labels against the authored conditions;
    # it is not empirical accuracy of any deployable model.
    if states['oracle_both']!=row['expected_atoms']:raise ValueError('Authored record labels disagree with atoms: '+row['id'])
    decisions={m:choice(a,row['request']['alternatives']) for m,a in states.items()}
    if decisions['oracle_both']!=row['expected_choice']:raise ValueError('Authored choice mismatch')
    conflicts=[]
    for p,s in row['expected_atoms'].items():
        if s!='conflicting':continue
        relevant=[r for r in details if r['expected_premise']==p]
        if {r['expected_polarity'] for r in relevant}!={'true','false'}:raise ValueError('Conflict inventory incomplete')
        conflicts.append(dict(premise=p,records=len(relevant),all_retrieved=all(not r['missed_relevant'] for r in relevant),all_polarities_correct=all(not r['polarity_error'] for r in relevant),both=all(not r['missed_relevant'] and not r['polarity_error'] for r in relevant)))
    return dict(id=row['id'],partition=row['partition'],family=row['family'],expected_choice=row['expected_choice'],expected_atoms=row['expected_atoms'],states=states,choices=decisions,records=details,conflicts=conflicts)


def summarize(rows):
    modes=rows[0]['choices'];metrics={}
    for m in modes:
        metrics[m]=dict(correct_choices=sum(r['choices'][m]==r['expected_choice'] for r in rows),wrong_choices=sum(r['choices'][m] is not None and r['choices'][m]!=r['expected_choice'] for r in rows),correct_resolutions=sum(r['expected_choice'] is not None and r['choices'][m]==r['expected_choice'] for r in rows),correct_atoms=sum(s==r['expected_atoms'][p] for r in rows for p,s in r['states'][m].items()),conflicts_recovered=sum(s=='conflicting' and r['states'][m][p]==s for r in rows for p,s in r['expected_atoms'].items()))
    records=[v for r in rows for v in r['records']];relevant=[v for v in records if v['expected_premise'] is not None];conflicts=[v for r in rows for v in r['conflicts']]
    return dict(rows=len(rows),records=len(records),relevant_records=len(relevant),expected_conflicts=len(conflicts),retrieval_errors=sum(v['missed_relevant'] for v in relevant),polarity_errors=sum(v['polarity_error'] for v in relevant),relevant_mislabeled_unrelated=sum(v['coverage_state']=='unrelated' for v in relevant),conflict_retrieval_complete=sum(v['all_retrieved'] for v in conflicts),conflict_polarity_complete=sum(v['all_polarities_correct'] for v in conflicts),conflict_joint_complete=sum(v['both'] for v in conflicts),metrics=metrics)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--coverage',type=Path,required=True);p.add_argument('--base',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    raw=a.coverage.read_bytes();data=json.loads(raw);rows=cases();base_sha=sha(a.base.read_bytes())
    if data['input_sha256']['base']!=base_sha or data['inventory_sha256']!=fingerprint(rows) or data['formal_qualification'] or not data['legacy_control_equal'] or not data['order_invariant']:raise ValueError('C58 lineage mismatch')
    captured=data['observations']['premise'];ledgers=data['record_coverage']
    if [r['id'] for r in rows]!=[r['id'] for r in captured] or set(ledgers)!={r['id'] for r in rows}:raise ValueError('C58 case inventory mismatch')
    audited=[diagnose_case(r,c,ledgers[r['id']]) for r,c in zip(rows,captured)]
    summaries={k:summarize([r for r in audited if r['partition']==k]) for k in sorted({r['partition'] for r in audited})};summaries['all']=summarize(audited)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,coverage_sha256=sha(raw),base_sha256=base_sha,coverage_source_snapshot_sha256=data['source_snapshot_sha256'],inventory_sha256=data['inventory_sha256'],summary=summaries,observations=audited,limitations=['Oracle modes use authored relevance/polarity labels, not predictions. They are counterfactual error attribution, not performance estimates or deployable upper bounds.','Composition removes runtime unresolved-record vetoes to isolate record-level errors. Recorded-vote choices are not the operational C57/C58 choices.','Synthetic correlated observations only; no independent review or qualification.'])
    if sha(a.coverage.read_bytes())!=report['coverage_sha256'] or sha(a.base.read_bytes())!=base_sha:raise ValueError('Inputs changed')
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2,sort_keys=True);f.write('\n')
    print(json.dumps(summaries['all'],indent=2))


if __name__=='__main__':main()
