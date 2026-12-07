#!/usr/bin/env python3
"""C41 schema-bound JSON record contract; no model or benchmark labels."""
import argparse
import copy
import hashlib
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_scoped_conditions import AND, OR, NOT, STATES, REF, record, summarize
from v9_9_3_eval_typed_facts import assess_typed, boolean, integer, category
from v9_9_3_reconstruct_kit_choice import fingerprint


def compact(x):return json.dumps(x,ensure_ascii=False,separators=(',',':'))
def sha(text):return hashlib.sha256(text.encode('utf8')).hexdigest()


SCHEMA=dict(id='inspection.v1',source_type='api',subject_key='asset_id',fields=[
    dict(key='channel',argument='record',predicate='channel',required=True,kind=dict(type='category',domain='channel',allowed=['sensor','manual'])),
    dict(key='locked',argument='cover',predicate='locked',required=False,kind=dict(type='boolean')),
    dict(key='free_bytes',argument='disk',predicate='free_bytes',required=False,kind=dict(type='integer',unit='bytes')),
    dict(key='status',argument='test',predicate='status',required=False,kind=dict(type='category',domain='test_status',allowed=['passed','failed'])),
])
FIELDS={f['key']:f for f in SCHEMA['fields']}
CLAIMS=(('locked',boolean(True),True,False,'eq'),('free_bytes',integer(9007199254740993,'bytes'),9007199254740993,9007199254740992,'ge'),('status',category('passed','test_status'),'passed','failed','eq'))


def make_record(subject,ident,values=None,raw=None,**metadata):
    raw=raw if raw is not None else compact(dict(asset_id=subject,channel='sensor')|(values or {}))
    return record(subject,ident,raw,source_type='api',sha256=sha(raw))|metadata


def inventory():
    rows=[]
    for a,b in itertools.combinations(CLAIMS,2):
        subject=f'{a[0]}-{b[0]}'
        claims=[dict(id=i,argument=FIELDS[c[0]]['argument'],predicate=FIELDS[c[0]]['predicate'],comparison=c[4],value=c[1]) for i,c in [('a',a),('b',b)]]
        aa=dict(op='atom',proposition='a');bb=dict(op='atom',proposition='b')
        def add(ident,kind,expr,ev,x,y,state,excluded,trace):
            rows.append(dict(id=f'{subject}:{ident}',kind=kind,family=subject,claims=claims,request=dict(subject_id=subject,reference_time=REF,evidence=ev,alternatives={'apply':expr,'reject':dict(op='not',term=expr)}),expected_atoms={'a':x,'b':y},expected_states={'apply':state,'reject':NOT[state]},expected_choice={'true':'apply','false':'reject'}.get(state),expected_excluded=excluded,expected_trace=trace))
        for op in ('all','any','exception'):
            expr=dict(op='any' if op=='any' else 'all',terms=[aa,dict(op='not',term=bb) if op=='exception' else bb])
            for x,y in itertools.product(STATES,repeat=2):
                ev=[];trace={}
                for i,c,s in [('a',a,x),('b',b,y)]:
                    support=[i+'_pos'] if s in ('true','conflicting') else [];contra=[i+'_neg'] if s in ('false','conflicting') else []
                    ev.extend(make_record(subject,eid,{c[0]:c[2]}) for eid in support)
                    ev.extend(make_record(subject,eid,{c[0]:c[3]}) for eid in contra)
                    if s=='unknown':ev.append(make_record(subject,i+'_missing',{c[0]:None}))
                    trace[i]=dict(support_ids=support,contradiction_ids=contra)
                table=OR if op=='any' else AND;state=table[STATES.index(x)][STATES.index(NOT[y] if op=='exception' else y)]
                add(f'{op}:{x}:{y}','composition',expr,ev,x,y,state,{},trace)
        expr=dict(op='all',terms=[aa,bb])
        # A malformed record also contains a valid field with the opposite
        # value. Rejection must be atomic rather than leaking that field.
        base={a[0]:a[3],b[0]:b[2]}
        bad_type=[] if b[1]['type']!='boolean' else 1
        variants=[
            ('bad_type',make_record(subject,'bad',base|{b[0]:bad_type}),'invalid_schema_record'),
            ('unknown_field',make_record(subject,'bad',base|{'undeclared':1}),'invalid_schema_record'),
            ('wrong_payload_subject',make_record(subject,'bad',base|{'asset_id':'other'}),'invalid_schema_record'),
            ('required_null',make_record(subject,'bad',base|{'channel':None}),'invalid_schema_record'),
            ('invalid_category',make_record(subject,'bad',base|{'channel':'unknown'}),'invalid_schema_record'),
            ('duplicate_key',make_record(subject,'bad',raw=compact(dict(asset_id=subject,channel='sensor')|base)[:-1]+','+compact(b[0])+':'+compact(b[3])+'}'),'invalid_schema_record'),
            ('record_hash',make_record(subject,'bad',base,sha256='0'*64),'record_digest_mismatch'),
            ('missing_hash',make_record(subject,'bad',base,sha256=None),'record_digest_mismatch'),
            ('wrong_source',make_record(subject,'bad',base,source_type='database'),'schema_source_mismatch'),
            ('wrong_metadata_subject',make_record(subject,'bad',base,subject_id='other'),'subject_not_explicitly_matched'),
            ('expired',make_record(subject,'bad',base,valid_until='2026-12-01T01:00:00Z'),'outside_validity'),
            ('policy',make_record(subject,'bad',base,source_type='policy_document'),'not_factual_source'),
            ('untrusted',make_record(subject,'bad',base,trust_tier='untrusted'),'untrusted'),
        ]
        for name,bad,reason in variants:
            for complete in (False,True):
                ev=[make_record(subject,'a_pos',{a[0]:a[2]}),bad]
                if complete:ev.append(make_record(subject,'b_pos',{b[0]:b[2]}))
                state='true' if complete else 'unknown'
                add(f'{name}:{complete}','isolation',expr,ev,'true',state,state,{'bad':reason},{'a':dict(support_ids=['a_pos'],contradiction_ids=[]),'b':dict(support_ids=['b_pos'] if complete else [],contradiction_ids=[])})
    return rows


def expected_provenance(row):
    result={};hashes={}
    for e in row['request']['evidence']:
        ident=e['id'];raw=e['excerpt'];hashes[ident]=sha(raw)
        if ident in row['expected_excluded']:continue
        obj=json.loads(raw);facts=[];paths={}
        for f in SCHEMA['fields']:
            k=f['key'];v=obj.get(k)
            if v is None:continue
            kind=f['kind'];typ=kind['type'];value=dict(type=typ,value=v)
            if typ=='integer':value['unit']=kind['unit']
            if typ=='category':value['domain']=kind['domain']
            facts.append(dict(argument=f['argument'],predicate=f['predicate'],value=value));paths['/'+k]=[f['argument'],f['predicate']]
        result[ident]=dict(raw_sha256=sha(raw),typed_sha256=sha(compact(facts)),fields=paths)
    return result,hashes


def assess_adapter(row,out,schema_sha):
    result=assess_typed(row,out['outcome']);records,hashes=expected_provenance(row)
    result['checks']['provenance']=out['schema_id']==SCHEMA['id'] and out['schema_sha256']==schema_sha and out['records']==records and out['raw_sha256']==hashes
    result['all_correct']=all(result['checks'].values());result['provenance']=out['records'];result['raw_sha256']=out['raw_sha256']
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--probe',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    rows=inventory();assert len({r['id'] for r in rows})==len(rows);source=source_snapshot();probe=digest(a.probe);schema_text=compact(SCHEMA);schema_sha=sha(schema_text)
    batch=[dict(case=r['request'],claims=r['claims']) for r in rows];reverse=[dict(case={**x['case'],'evidence':list(reversed(x['case']['evidence']))},claims=list(reversed(x['claims']))) for x in batch]
    with tempfile.TemporaryDirectory(prefix='alr-c41-') as tmp:
        schema=Path(tmp)/'schema.json';schema.write_bytes(schema_text.encode('utf8'));path=Path(tmp)/'batch.json';binary=str(a.probe.resolve())
        def run(data):
            path.write_text(compact(data),encoding='utf8');out=json.loads(subprocess.check_output([binary,str(schema),schema_sha,str(path)],encoding='utf8',timeout=120))
            if out['request_sha256']!=digest(path) or out['schema_sha256']!=schema_sha or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(data):raise ValueError('Probe identity mismatch')
            return out['outcomes'],out['request_sha256']
        actual,request_sha=run(batch);rev,reverse_sha=run(reverse)
        if actual!=rev:raise ValueError('Order-dependent evaluation')
        checked=[assess_adapter(r,o,schema_sha) for r,o in zip(rows,actual)]
        rejected={}
        def reject(name,data,sc=SCHEMA,pin=None):
            schema.write_bytes(compact(sc).encode('utf8'));path.write_text(compact(data),encoding='utf8');proc=subprocess.run([binary,str(schema),pin or digest(schema),str(path)],capture_output=True,encoding='utf8',timeout=30)
            if proc.returncode==0 or proc.stdout.strip():raise ValueError('Invalid request accepted: '+name)
            rejected[name]=dict(exit_code=proc.returncode,error=proc.stderr.strip())
        reject('wrong_schema_digest',batch[:1],pin='0'*64)
        bad=copy.deepcopy(SCHEMA);bad['fields'].append(copy.deepcopy(bad['fields'][0]));reject('duplicate_schema_binding',batch[:1],bad)
        bad=copy.deepcopy(SCHEMA);bad['fields'][1]['key']='asset_id';reject('subject_field_collision',batch[:1],bad)
        bad=copy.deepcopy(SCHEMA);bad['fields'][0]['kind']['allowed']=['sensor','sensor'];reject('duplicate_categories',batch[:1],bad)
        for name,field,value in [('unknown_claim','predicate','other'),('wrong_unit','value',integer(1,'kb')),('wrong_type','value',boolean(True))]:
            x=copy.deepcopy(batch[0]);x['claims'][1][field]=value;reject(name,[x])
    if digest(a.probe)!=probe or source_snapshot()!=source:raise ValueError('Inputs changed')
    summary=summarize(checked)|{'exact_trace':sum(r['checks']['exact_trace'] for r in checked),'provenance':sum(r['checks']['provenance'] for r in checked)}
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,probe_sha256=probe,schema=SCHEMA,schema_sha256=schema_sha,inventory_sha256=fingerprint(rows),request_sha256=request_sha,reversed_request_sha256=reverse_sha,order_invariant=True,summary=summary,by_kind={k:summarize([r for r in checked if r['kind']==k]) for k in sorted({r['kind'] for r in checked})},invalid_requests_rejected=rejected,observations=checked,limitations=['Synthetic flat JSON records, not live authenticated API or database integration.','Pinned schema and raw digest are caller supplied, not signatures or tenant authorization. Metadata validity and source type are asserted.','No automatic schema inference, unit conversion, nested JSON, or natural-language extraction.','No model changes, serving activation, or general benchmark improvement.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps({'summary':summary,'by_kind':report['by_kind'],'invalid_requests_rejected':list(rejected)},indent=2))
    for r in checked:
        if not r['all_correct']:print('mismatch',r['id'],r['checks'])


if __name__=='__main__':main()
