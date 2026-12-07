#!/usr/bin/env python3
"""C40 structured observation contract, with no natural-language gold conversion."""
import argparse
import copy
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_scoped_conditions import AND, OR, NOT, STATES, REF, record, assess, summarize
from v9_9_3_reconstruct_kit_choice import fingerprint


def boolean(v):return dict(type='boolean',value=v)
def integer(v,u):return dict(type='integer',value=v,unit=u)
def category(v,d):return dict(type='category',value=v,domain=d)


# Each field is explicitly scalar. Values include exact equality boundaries,
# negative integers, and unit/domain distinctions. These are input contracts,
# not labels inferred from the C39 text or from the Decisions benchmark.
FAMILIES=(
    ('assembly',('clamp','locked','eq',boolean(True),boolean(True),boolean(False)),('shaft','torque','ge',integer(40,'Nm'),integer(40,'Nm'),integer(39,'Nm'))),
    ('cold_storage',('door','position','eq',category('closed','door_position'),category('closed','door_position'),category('open','door_position')),('sensor','temperature','le',integer(-18,'C'),integer(-18,'C'),integer(-17,'C'))),
    ('dispatch',('parcel','count','eq',integer(4,'count'),integer(4,'count'),integer(5,'count')),('label','readable','eq',boolean(True),boolean(True),boolean(False))),
    ('archive',('copy','checksum_status','eq',category('verified','checksum_status'),category('verified','checksum_status'),category('mismatch','checksum_status')),('storage','free_bytes','ge',integer(9007199254740993,'bytes'),integer(9007199254740993,'bytes'),integer(9007199254740992,'bytes'))),
)


def claim(ident,spec):
    a,p,op,v,_,_=spec
    return dict(id=ident,argument=a,predicate=p,comparison=op,value=v)


def fact(spec,value,**overrides):
    return dict(argument=spec[0],predicate=spec[1],value=value)|overrides


def observation(family,ident,facts,**extra):
    return record(family,ident,json.dumps(facts,separators=(',',':')),**extra)


def inventory():
    rows=[]
    for family,a,b in FAMILIES:
        claims=[claim('a',a),claim('b',b)]
        aa={'op':'atom','proposition':'a'};bb={'op':'atom','proposition':'b'}
        def add(ident,kind,expr,evidence,x,y,expected,excluded,trace):
            rows.append(dict(id=f'{family}:{ident}',family=family,kind=kind,request=dict(subject_id=family,reference_time=REF,evidence=evidence,alternatives={'apply':expr,'reject':{'op':'not','term':expr}}),claims=claims,expected_states={'apply':expected,'reject':NOT[expected]},expected_atoms={'a':x,'b':y},expected_choice={'true':'apply','false':'reject'}.get(expected),expected_excluded=excluded,expected_trace=trace))
        for op in ('all','any','all_with_exception'):
            expr={'op':'any' if op=='any' else 'all','terms':[aa,{'op':'not','term':bb} if op=='all_with_exception' else bb]}
            for x,y in itertools.product(STATES,repeat=2):
                evidence=[];trace={}
                for ident,state,spec in [('a',x,a),('b',y,b)]:
                    support=[ident+'_pos'] if state in ('true','conflicting') else [];contra=[ident+'_neg'] if state in ('false','conflicting') else []
                    for eid in support:evidence.append(observation(family,eid,[fact(spec,spec[4])]))
                    for eid in contra:evidence.append(observation(family,eid,[fact(spec,spec[5])]))
                    if state=='unknown':evidence.append(observation(family,ident+'_other',[fact(spec,spec[4],predicate='unrelated_field')]))
                    trace[ident]={'support_ids':support,'contradiction_ids':contra}
                table=OR if op=='any' else AND;expected=table[STATES.index(x)][STATES.index(NOT[y] if op=='all_with_exception' else y)]
                add(f'{op}:{x}:{y}','composition',expr,evidence,x,y,expected,{},trace)
        expr={'op':'all','terms':[aa,bb]}
        incompatible=boolean(True) if b[3]['type']!='boolean' else integer(1,'count')
        variants=[
            ('wrong_argument',[fact(b,b[4],argument='other')],{},None),
            ('wrong_predicate',[fact(b,b[4],predicate='different')],{},None),
            ('wrong_type',[fact(b,incompatible)],{},None),
            ('wrong_subject',[fact(b,b[4])],{'subject_id':'other'},'subject_not_explicitly_matched'),
            ('expired',[fact(b,b[4])],{'valid_until':'2026-12-01T01:00:00Z'},'outside_validity'),
            ('policy',[fact(b,b[4])],{'source_type':'policy_document'},'not_factual_source'),
            ('duplicate',[fact(b,b[4]),fact(b,b[5])],{},'invalid_typed_record'),
            ('unknown_field',[fact(b,b[4],extra=True)],{},'invalid_typed_record'),
            ('malformed',[],{'excerpt':'not JSON'},'invalid_typed_record'),
            ('untrusted',[fact(b,b[4])],{'trust_tier':'untrusted'},'untrusted'),
        ]
        if b[3]['type']=='integer':variants.append(('wrong_unit',[fact(b,integer(b[4]['value'],'other_unit'))],{},None))
        if a[3]['type']=='category':variants.append(('other_domain',[fact(b,b[4],predicate='unrelated'),fact(a,category(a[4]['value'],'other_domain'))],{},None))
        for name,values,extra,reason in variants:
            for complete in (False,True):
                evidence=[observation(family,'a_pos',[fact(a,a[4])]),observation(family,'distractor',values,**extra)]
                if complete:evidence.append(observation(family,'b_pos',[fact(b,b[4])]))
                state='true' if complete else 'unknown';trace={'a':{'support_ids':['a_pos'],'contradiction_ids':[]},'b':{'support_ids':['b_pos'] if complete else [],'contradiction_ids':[]}}
                add(f'{name}:{complete}','isolation',expr,evidence,'true',state,state,{'distractor':reason} if reason else {},trace)
    return rows


def assess_typed(row,out):
    result=assess(row,out)
    traces={k:{field:v[field] for field in ('support_ids','contradiction_ids')} for k,v in out['atoms'].items()}
    result['checks']['exact_trace']=traces==row['expected_trace']
    result['all_correct']=all(result['checks'].values())
    return result


def invalid_inventory(batch):
    base=batch[0]
    rows={}
    for name in ('missing_binding','extra_binding','duplicate_binding','ordered_boolean','duplicate_evidence_id','empty_condition'):
        case=copy.deepcopy(base)
        if name=='missing_binding':case['claims'].pop()
        elif name=='extra_binding':case['claims'].append(dict(case['claims'][0],id='unused'))
        elif name=='duplicate_binding':case['claims'].append(copy.deepcopy(case['claims'][0]))
        elif name=='ordered_boolean':case['claims'][0]['comparison']='ge'
        elif name=='duplicate_evidence_id':case['case']['evidence'].append(copy.deepcopy(case['case']['evidence'][0]))
        else:case['case']['alternatives']['apply']={'op':'all','terms':[]}
        rows[name]=case
    return rows


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--probe',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    rows=inventory();assert len({r['id'] for r in rows})==len(rows);source=source_snapshot();probe=digest(a.probe)
    batch=[dict(case=r['request'],claims=r['claims']) for r in rows]
    reverse=[dict(case={**x['case'],'evidence':list(reversed(x['case']['evidence']))},claims=list(reversed(x['claims']))) for x in batch]
    def run(data):
        with tempfile.TemporaryDirectory(prefix='alr-c40-') as tmp:
            path=Path(tmp)/'batch.json';path.write_text(json.dumps(data,ensure_ascii=False),encoding='utf8');out=json.loads(subprocess.check_output([str(a.probe.resolve()),str(path)],encoding='utf8',timeout=120))
            if out['request_sha256']!=digest(path) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(data):raise ValueError('Probe binding failure')
            return out['outcomes'],out['request_sha256']
    observed,sha=run(batch);reversed_observed,reverse_sha=run(reverse)
    if observed!=reversed_observed:raise ValueError('Order-dependent outcome')
    checked=[assess_typed(r,o) for r,o in zip(rows,observed)]
    rejected={}
    with tempfile.TemporaryDirectory(prefix='alr-c40-invalid-') as tmp:
        path=Path(tmp)/'batch.json'
        for name,case in invalid_inventory(batch).items():
            path.write_text(json.dumps([case]),encoding='utf8')
            proc=subprocess.run([str(a.probe.resolve()),str(path)],capture_output=True,encoding='utf8',timeout=30)
            if proc.returncode==0 or proc.stdout.strip():raise ValueError('Invalid request produced an outcome: '+name)
            rejected[name]={'exit_code':proc.returncode,'request_sha256':digest(path),'error':proc.stderr.strip()}
    def metrics(rs):return summarize(rs)|{'exact_trace':sum(r['checks']['exact_trace'] for r in rs)}
    if digest(a.probe)!=probe or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,probe_sha256=probe,inventory_sha256=fingerprint(rows),request_sha256=sha,reversed_request_sha256=reverse_sha,order_invariant=True,summary=metrics(checked),by_kind={k:metrics([r for r in checked if r['kind']==k]) for k in sorted({r['kind'] for r in checked})},invalid_requests_rejected=rejected,observations=checked,limitations=['Explicit typed input and caller-provided claim bindings, not automatic extraction or authentication.','Single-valued field contract; category inequality requires equal declared domain, integers exact same unit. No unit conversion or schema registry.','Synthetic correlated combinations; no independent human review or Decisions accuracy claim.','Research only; no model or serving changes.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps({'summary':report['summary'],'by_kind':report['by_kind']},indent=2))
    for r in checked:
        if not r['all_correct']:print('mismatch',r['id'],r['checks'])


if __name__=='__main__':main()
