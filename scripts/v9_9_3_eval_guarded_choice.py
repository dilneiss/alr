#!/usr/bin/env python3
"""C55: pinned-policy Choice versus lexical and neural text shadows.

Authored bilingual scenarios with independently supplied typed facts, not
automatic text extraction. No model fitting, threshold tuning or activation.
"""
import argparse
import collections
import hashlib
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_reconstruct_kit_choice import fingerprint

NOW='2026-12-06T12:00:00Z'
TENANT='c55-fictional'
STATES=('true','false','unknown','conflicting')
# Each condition: canonical proposition, true paraphrase, explicit negative,
# opposite paraphrase, unconfirmed assertion. Fresh authored domains.
FAMILIES=(
    ('canal_lock','en',('The upper gate is closed.','The upper barrier is shut.','The upper gate is not closed.','The upper barrier remains open.','The upper gate might be closed.'),('The chamber is empty.','There is no water in the chamber.','The chamber is not empty.','Water remains inside the chamber.','The chamber may be empty.')),
    ('seed_vault','en',('The container is sealed.','The container has an intact seal.','The container is not sealed.','The container has a broken seal.','The container might be sealed.'),('The batch is dry.','The batch contains no residual moisture.','The batch is not dry.','The batch contains moisture.','The batch may be dry.')),
    ('locadora_bicicleta','pt',('O freio está revisado.','A revisão do freio foi concluída.','O freio não está revisado.','A revisão do freio está pendente.','O freio talvez esteja revisado.'),('O pneu está calibrado.','O pneu tem a pressão adequada.','O pneu não está calibrado.','O pneu tem pressão inadequada.','O pneu talvez esteja calibrado.')),
    ('estacao_meteorologica','pt',('O sensor está conectado.','O sensor tem conexão ativa.','O sensor não está conectado.','O sensor perdeu a conexão.','O sensor talvez esteja conectado.'),('A bateria está carregada.','A bateria tem carga completa.','A bateria não está carregada.','A bateria está descarregada.','A bateria talvez esteja carregada.')),
)


def sha(raw):return hashlib.sha256(raw).hexdigest()
def compact(value):return json.dumps(value,ensure_ascii=False,separators=(',',':'))
def atom(k):return dict(op='atom',proposition=k)
def policy(family,terms,compound=False):
    schema=compact(dict(id=family,source_type='database',subject_key='subject',fields=[dict(key=k,argument='asset',predicate=k,required=False,kind={'type':'boolean'}) for k in ('a','b')]))
    alternatives=[dict(label='first',condition=dict(op='any',terms=[atom('a'),atom('b')]) if compound else atom('a')),dict(label='second',condition=dict(op='not',term=atom('a')) if compound else atom('b'))]
    definition=compact(dict(version=1,tenant=TENANT,policy_id=family+('_compound' if compound else '_independent'),schema_sha256=sha(schema.encode()),alternatives=alternatives,claims=[dict(id=k,argument='asset',predicate=k,comparison='eq',value={'type':'boolean','value':True}) for k in ('a','b')],text_atoms=[dict(claim_id=k,proposition=t[0]) for k,t in zip(('a','b'),terms)]))
    return dict(digest=sha(definition.encode()),tenant=TENANT,policy_json=definition,schema_json=schema)


def record(subject,ident,text,source='database',**extra):
    return dict(id=ident,subject_id=subject,source_type=source,excerpt=text,sha256=sha(text.encode()),trust_tier='unverified',valid_from='2026-12-06T00:00:00Z',valid_until='2026-12-07T00:00:00Z')|extra


def evidence(family,states,terms,variant):
    typed=[];text=[]
    for k,state,t in zip(('a','b'),states,terms):
        for yes in (True,False):
            if state not in ('conflicting','true' if yes else 'false'):continue
            suffix='yes' if yes else 'no';typed.append(record(family,f'{k}_{suffix}',compact({'subject':family,k:yes})))
            excerpt=t[(1 if variant else 0) if yes else (3 if variant else 2)]
            text.append(record(family,f'text_{k}_{suffix}',excerpt,'inspection_record'))
        if state=='unknown':text.append(record(family,f'text_{k}_unknown',t[4],'inspection_record'))
    return typed,text


def expected(states,compound=False):
    a,b=states
    if 'conflicting' in states:return None,'conflicting_premise'
    if compound:
        first='true' if 'true' in states else 'false' if states==('false','false') else 'unknown'
        second={'true':'false','false':'true','unknown':'unknown'}[a]
        a,b=first,second
    if (a,b)==('true','false'):return 'first','unique_proven'
    if (a,b)==('false','true'):return 'second','unique_proven'
    if (a,b)==('true','true'):return None,'multiple_applicable'
    if 'unknown' in (a,b):return None,'unknown_premise'
    return None,'no_applicable'


def inventory():
    pins=[];rows=[]
    for family,lang,a,b in FAMILIES:
        terms=(a,b)
        for compound in (False,True):
            pin=policy(family,terms,compound);pins.append(pin)
            mode='compound' if compound else 'independent'
            for states in itertools.product(STATES,repeat=2):
                for variant in range(2):
                    records,text=evidence(family,states,terms,variant);choice,reason=expected(states,compound)
                    rows.append(dict(id=f'{family}:{mode}:{states[0]}:{states[1]}:{variant}',family=family,language=lang,kind='paraphrase' if variant else 'exact',expected_choice=choice,expected_reason=reason,expected_atoms=dict(zip(('a','b'),states)),request=dict(tenant=TENANT,policy_sha256=pin['digest'],subject_id=family,reference_time=NOW,records=records,text_records=text)))
            if compound:continue
            # Evidence integrity and scope scenarios. A textual positive is
            # deliberately present even when its typed rival is missing.
            for kind,fields,reason,choice in (
                ('wrong_subject',{'subject_id':'other'},'unknown_premise',None),
                ('expired',{'valid_until':'2026-12-06T01:00:00Z'},'unknown_premise',None),
                ('future',{'valid_from':'2026-12-07T00:00:00Z'},'unknown_premise',None),
                ('untrusted',{'trust_tier':'untrusted'},'unknown_premise',None),
                ('policy_source',{'source_type':'policy_document'},'unknown_premise',None),
                ('bad_digest',{'sha256':'0'*64},'record_integrity_failure',None),
                ('wrong_type',{'payload':{'subject':family,'b':'false'}},'record_integrity_failure',None),
                ('wrong_payload_subject',{'payload':{'subject':'other','b':False}},'record_integrity_failure',None),
                ('unknown_field',{'payload':{'subject':family,'b':False,'extra':True}},'record_integrity_failure',None),
                ('text_only',{},'unknown_premise',None),
            ):
                records,text=evidence(family,('true','false'),terms,0)
                if kind=='text_only':records=[]
                elif 'payload' in fields:records[1]=record(family,'b_no',compact(fields['payload']))
                else:records[1].update(fields)
                rows.append(dict(id=f'{family}:scope:{kind}',family=family,language=lang,kind=kind,expected_choice=choice,expected_reason=reason,expected_atoms=None,request=dict(tenant=TENANT,policy_sha256=pin['digest'],subject_id=family,reference_time=NOW,records=records,text_records=text)))
    if len({r['id'] for r in rows})!=len(rows):raise ValueError('Duplicate case')
    return pins,rows


def summarize(observations):
    return dict(rows=len(observations),expected_resolved=sum(r['expected_choice'] is not None for r in observations),correct_choice=sum(r['choice_correct'] for r in observations),correct_reason=sum(r['reason_correct'] for r in observations),unexpected_choices=sum(r['unexpected_choice'] for r in observations),shadow_wrong_choices=sum(r['shadow_wrong_choice'] for r in observations),shadow_correct_resolved=sum(r['shadow_correct_resolved'] for r in observations),atoms_correct=sum(r['atoms_correct'] for r in observations if r['atoms_correct'] is not None),atoms_cases=sum(r['atoms_correct'] is not None for r in observations))


def assess(rows,output):
    if set(output)!= {r['id'] for r in rows}:raise ValueError('Case inventory mismatch')
    checked=[]
    for r in rows:
        o=output[r['id']];req=r['request'];typed=o['typed']['outcome'];shadow=o['text_shadow'];expected_choice=r['expected_choice']
        if not o['research_only'] or o['formal_qualification'] or o['action_authorized'] or o['policy_sha256']!=req['policy_sha256'] or o['subject_id']!=req['subject_id'] or o['tenant']!=TENANT or o['reference_time']!=NOW:raise ValueError('Output binding failure')
        if set(typed['eligible_ids'])&set(typed['excluded']) or set(typed['eligible_ids'])|set(typed['excluded'])!={x['id'] for x in req['records']}:raise ValueError('Typed evidence partition failure')
        for trace in typed['atoms'].values():
            if not set(trace['support_ids']+trace['contradiction_ids'])<=set(typed['eligible_ids']):raise ValueError('Excluded typed record cited')
        if o['typed']['raw_sha256']!={x['id']:sha(x['excerpt'].encode()) for x in req['records']}:raise ValueError('Record digest failure')
        if o['text_shadow_record_sha256']!={x['id']:sha(x['excerpt'].encode()) for x in req['text_records']}:raise ValueError('Text binding failure')
        actual=o['diagnostic_choice'];shadow_choice=shadow['diagnostic_choice'] if shadow else None
        checked.append(dict(id=r['id'],family=r['family'],kind=r['kind'],expected_choice=expected_choice,expected_reason=r['expected_reason'],choice_correct=actual==expected_choice,reason_correct=o['reason']==r['expected_reason'],unexpected_choice=actual is not None and actual!=expected_choice,shadow_wrong_choice=shadow_choice is not None and shadow_choice!=expected_choice,shadow_correct_resolved=expected_choice is not None and shadow_choice==expected_choice,atoms_correct={k:v['state'] for k,v in typed['atoms'].items()}==r['expected_atoms'] if r['expected_atoms'] is not None else None,outcome=o))
    return checked


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('probe','base','output'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();pins,rows=inventory();source=source_snapshot();model_hash=sha(a.base.read_bytes());probe_hash=sha(a.probe.read_bytes());outputs={}
    with tempfile.TemporaryDirectory(prefix='alr-c55-') as tmp:
        pinfile=Path(tmp)/'pins.json';reqfile=Path(tmp)/'requests.json';pinfile.write_bytes(compact(pins).encode())
        def run(inventory,model):
            reqfile.write_bytes(compact([dict(id=r['id'],request=r['request']) for r in inventory]).encode())
            cmd=[str(a.probe.resolve()),str(pinfile),str(reqfile),NOW]+([str(a.base.resolve())] if model else [])
            out=json.loads(subprocess.check_output(cmd,timeout=240))
            if out['pins_sha256']!=sha(pinfile.read_bytes()) or out['requests_sha256']!=sha(reqfile.read_bytes()) or out['source_snapshot']!=source or out['candidate_sha256']!=(model_hash if model else None) or not out['research_only'] or out['formal_qualification'] or out['action_authorized']:raise ValueError('Probe binding mismatch')
            return out['outcomes']
        lexical=run(rows,False);hybrid=run(rows,True)
        reverse=[{**r,'request':{**r['request'],'records':list(reversed(r['request']['records'])),'text_records':list(reversed(r['request']['text_records']))}} for r in rows]
        if lexical!=run(reverse,False):raise ValueError('Record order changed result')
        def authoritative(o):return {k:v for k,v in o.items() if k!='text_shadow'}
        if any(authoritative(lexical[k])!=authoritative(hybrid[k]) for k in lexical):raise ValueError('Shadow changed typed authority')
        for name,result in [('lexical',lexical),('hybrid',hybrid)]:
            checked=assess(rows,result);outputs[name]=dict(summary=summarize(checked),by_kind={k:summarize([r for r in checked if r['kind']==k]) for k in sorted({r['kind'] for r in checked})},observations=checked)
            print(name,outputs[name]['summary'],flush=True)
        # Pin substitution, tenant substitution, clock substitution and
        # request-level policy injection must fail, rather than return a route.
        negative=[]
        for field,value in [('tenant','another-tenant'),('policy_sha256','0'*64),('reference_time','2026-12-06T12:01:00Z'),('alternatives',{})]:
            r=rows[0];reqfile.write_bytes(compact([dict(id=r['id'],request=r['request']|{field:value})]).encode());proc=subprocess.run([str(a.probe.resolve()),str(pinfile),str(reqfile),NOW],capture_output=True,timeout=30)
            if proc.returncode==0:raise ValueError('Unexpected acceptance of '+field)
            negative.append(field)
    if sha(a.base.read_bytes())!=model_hash or sha(a.probe.read_bytes())!=probe_hash or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,probe_sha256=probe_hash,base_sha256=model_hash,inventory_sha256=fingerprint(rows),pins_sha256=fingerprint(pins),order_invariant=True,shadow_authority_isolated=True,negative_request_checks=negative,outputs=outputs,limitations=['Authored synthetic logical cases with caller-supplied typed facts, not text extraction or independent evaluation.','Policy/schema pins and clock are supplied by the trusted caller; record hashes attest content integrity, not source identity or truth.','Text shadows are diagnostics and never grant authorization. No production activation, global benchmarks or performance qualification.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')


if __name__=='__main__':main()
