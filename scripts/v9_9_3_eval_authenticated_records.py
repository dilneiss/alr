#!/usr/bin/env python3
"""C42 cross-language HMAC and session replay contract; synthetic keys only."""
import argparse
import copy
import hashlib
import hmac
import json
import struct
import subprocess
import tempfile
from datetime import datetime, timezone
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_schema_adapter import SCHEMA, compact, sha, inventory, assess_adapter
from v9_9_3_reconstruct_kit_choice import fingerprint

KEY=bytes(range(32))  # Public test vector, never a production secret.
SCHEMA_SHA=sha(compact(SCHEMA))
NOW=int(datetime.fromisoformat('2026-12-01T12:00:00+00:00').timestamp())
CONFIG=dict(tenant='tenant-a',source='source-a',key_id='key-v1',schema_sha256=SCHEMA_SHA,capacity=1024)


def tag(e,key=KEY):
    message=b'ALR-RESEARCH-RECORD-V1\0'
    for name in ('tenant','source','key_id','schema_sha256','nonce','evidence_json'):
        value=e[name].encode('utf8');message+=struct.pack('>Q',len(value))+value
    message+=struct.pack('>qq',e['issued_at'],e['expires_at'])
    return hmac.new(key,message,hashlib.sha256).hexdigest()


def signed(row,prefix,now=NOW,ttl=120):
    request=dict(case=copy.deepcopy(row['request']),claims=copy.deepcopy(row['claims']));ev=request['case']['evidence'];request['case']['evidence']=[]
    request['case']['reference_time']=datetime.fromtimestamp(now,timezone.utc).isoformat()
    envelopes=[]
    for i,record in enumerate(ev):
        e={k:CONFIG[k] for k in ('tenant','source','key_id','schema_sha256')}
        e.update(nonce=f'{prefix}:{i}',issued_at=now,expires_at=now+ttl,evidence_json=compact(record));e['mac_hex']=tag(e);envelopes.append(e)
    return dict(now=now,input=dict(request=request,envelopes=envelopes))


def inventory_sessions():
    rows=[r for r in inventory() if r['kind']=='composition'];base=next(r for r in rows if r['id']=='locked-free_bytes:all:true:true')
    sessions=[]
    def ok(name,step,row=base):return dict(name=name,step=step,expected_row=row,error=None)
    def fail(name,step,error):return dict(name=name,step=step,expected_row=None,error=error)
    sessions.append(dict(name='composition',capacity=1024,steps=[ok(r['id'],signed(r,f'case{i}'),r) for i,r in enumerate(rows)]))
    fresh=signed(base,'replay')
    sessions.append(dict(name='replay',capacity=8,steps=[ok('first',fresh),fail('repeat',fresh,'replayed nonce')]))
    # Every altered envelope must fail, and the intact batch must remain
    # usable after failure. Mutations include correctly re-signed wrong scope.
    for field,value,resign,error in [
        ('tenant','tenant-b',True,'envelope binding mismatch'),
        ('source','source-b',True,'envelope binding mismatch'),
        ('key_id','key-v2',True,'envelope binding mismatch'),
        ('schema_sha256','0'*64,True,'envelope binding mismatch'),
        ('nonce','different',False,'record authentication failed'),
        ('issued_at',NOW-1,False,'record authentication failed'),
        ('expires_at',NOW+121,False,'record authentication failed'),
        ('issued_at',NOW+1,True,'envelope outside freshness window'),
        ('expires_at',NOW,True,'envelope outside freshness window'),
        ('expires_at',NOW+301,True,'envelope outside freshness window'),
        ('mac_hex','0'*64,False,'record authentication failed'),
    ]:
        good=signed(base,'auth');bad=copy.deepcopy(good);e=bad['input']['envelopes'][1];e[field]=value
        if resign:e['mac_hex']=tag(e)
        name=f'{field}:{value}:{resign}'
        sessions.append(dict(name=name,capacity=8,steps=[fail('altered_second_record',bad,error),ok('intact_after_failure',good)]))
    for name,mutate,resign,error in [
        ('payload_rehashed',lambda r:r|{'excerpt':compact({'asset_id':base['family'],'channel':'sensor','free_bytes':0}),'sha256':sha(compact({'asset_id':base['family'],'channel':'sensor','free_bytes':0}))},False,'record authentication failed'),
        ('validity_tamper',lambda r:r|{'valid_until':'2027-01-01T00:00:00Z'},False,'record authentication failed'),
        ('uri_tamper',lambda r:r|{'uri':'https://example.invalid/other'},False,'record authentication failed'),
        ('trust_tamper',lambda r:r|{'trust_tier':'verified_internal'},False,'record authentication failed'),
        ('signed_expired_record',lambda r:r|{'valid_until':'2026-12-01T01:00:00Z'},True,'authenticated record rejected'),
        ('signed_wrong_subject',lambda r:r|{'subject_id':'other'},True,'authenticated record rejected'),
        ('signed_bad_digest',lambda r:r|{'sha256':'0'*64},True,'authenticated record rejected'),
        ('signed_policy',lambda r:r|{'source_type':'policy_document'},True,'authenticated record rejected'),
        ('signed_untrusted',lambda r:r|{'trust_tier':'untrusted'},True,'authenticated record rejected'),
        ('duplicate_record_id',lambda r:r|{'id':'a_pos'},True,'duplicate signed record ID'),
    ]:
        good=signed(base,'metadata');bad=copy.deepcopy(good);e=bad['input']['envelopes'][1];e['evidence_json']=compact(mutate(json.loads(e['evidence_json'])))
        if resign:e['mac_hex']=tag(e)
        sessions.append(dict(name=name,capacity=8,steps=[fail('altered_second_record',bad,error),ok('intact_after_failure',good)]))
    good=signed(base,'batch');bad=copy.deepcopy(good);bad['input']['envelopes'][1]['nonce']=bad['input']['envelopes'][0]['nonce'];bad['input']['envelopes'][1]['mac_hex']=tag(bad['input']['envelopes'][1]);sessions.append(dict(name='duplicate_nonce',capacity=8,steps=[fail('duplicate',bad,'replayed nonce'),ok('intact_after_failure',good)]))
    bad=copy.deepcopy(good);bad['input']['request']['case']['evidence']=base['request']['evidence'];sessions.append(dict(name='unsigned_injection',capacity=8,steps=[fail('unsigned',bad,'unsigned evidence forbidden'),ok('intact_after_failure',good)]))
    bad=copy.deepcopy(good);bad['input']['request']['case']['reference_time']='2026-12-01T11:59:59Z';sessions.append(dict(name='reference_clock',capacity=8,steps=[fail('historical_reference',bad,'reference time differs'),ok('intact_after_failure',good)]))
    bad=copy.deepcopy(good);bad['input']['request']['claims'][1]['predicate']='unknown';sessions.append(dict(name='invalid_claim',capacity=8,steps=[fail('invalid_claim',bad,'claim field not declared'),ok('intact_after_failure',good)]))
    bad=copy.deepcopy(good);bad['input']['envelopes'][1]['mac_hex']=tag(bad['input']['envelopes'][1],bytes([99])*32);sessions.append(dict(name='wrong_secret',capacity=8,steps=[fail('wrong_secret',bad,'record authentication failed'),ok('intact_after_failure',good)]))
    first=signed(base,'capacity',ttl=5);second=signed(base,'new');after=signed(base,'capacity',now=NOW+5);old=copy.deepcopy(first);old['now']=NOW+5;old['input']['request']['case']['reference_time']=after['input']['request']['case']['reference_time'];rollback=signed(base,'rollback',now=NOW+4)
    sessions.append(dict(name='capacity_expiration_clock',capacity=2,steps=[ok('fill',first),fail('no_live_eviction',second,'replay capacity exhausted'),ok('expired_entries_pruned',after),fail('clock_rollback',rollback,'clock rollback')]))
    sessions.append(dict(name='expired_envelope',capacity=8,steps=[ok('first',first),fail('expired_replay',old,'envelope outside freshness window')]))
    return sessions


def assess_step(expected,actual):
    row=expected['expected_row'];accepted=row is not None
    if actual['accepted']!=accepted:return False
    if not accepted:return 'result' not in actual and expected['error'] in actual['error']
    result=actual['result'];trace={}
    for e in expected['step']['input']['envelopes']:
        trace[json.loads(e['evidence_json'])['id']]=dict(nonce=e['nonce'],evidence_sha256=sha(e['evidence_json']),issued_at=e['issued_at'],expires_at=e['expires_at'])
    return all(result[k]==CONFIG[k] for k in ('tenant','source','key_id')) and result['records']==trace and assess_adapter(row,result['adapter'],SCHEMA_SHA)['all_correct']


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--probe',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    sessions=inventory_sessions();source=source_snapshot();probe=digest(a.probe);observations=[]
    with tempfile.TemporaryDirectory(prefix='alr-c42-') as tmp:
        schema=Path(tmp)/'schema.json';schema.write_bytes(compact(SCHEMA).encode('utf8'));config=Path(tmp)/'config.json';path=Path(tmp)/'steps.json'
        for session in sessions:
            config.write_text(compact(CONFIG|dict(key_hex=KEY.hex(),capacity=session['capacity'])),encoding='utf8');path.write_text(compact([s['step'] for s in session['steps']]),encoding='utf8')
            out=json.loads(subprocess.check_output([str(a.probe.resolve()),str(schema),str(config),str(path)],encoding='utf8',timeout=120))
            if out['request_sha256']!=digest(path) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(session['steps']):raise ValueError('Probe binding failure')
            for exp,actual in zip(session['steps'],out['outcomes']):
                observations.append(dict(session=session['name'],name=exp['name'],expected_accepted=exp['expected_row'] is not None,expected_error=exp['error'],correct=assess_step(exp,actual),outcome=actual))
    if digest(a.probe)!=probe or source_snapshot()!=source:raise ValueError('Inputs changed')
    summary=dict(steps=len(observations),correct=sum(r['correct'] for r in observations),valid_accepted=sum(r['correct'] and r['expected_accepted'] for r in observations),invalid_rejected=sum(r['correct'] and not r['expected_accepted'] for r in observations),unexpected_accepts=sum(not r['expected_accepted'] and r['outcome']['accepted'] for r in observations),sessions=len(sessions))
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,probe_sha256=probe,schema_sha256=SCHEMA_SHA,inventory_sha256=fingerprint(sessions),summary=summary,observations=observations,limitations=['Public synthetic HMAC test key and offline trusted clock/config, not production credentials or live source authentication.','Symmetric HMAC authenticates possession of the shared key; not public-key signature or nonrepudiation.','Replay prevention is scoped to a single verifier instance; no persistent or distributed nonce store, key rotation or revocation.','Only source-record metadata is authenticated, not caller decision rules or action authorization.','No serving or general accuracy improvement claimed.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(summary,indent=2))
    for r in observations:
        if not r['correct']:print('mismatch',r['session'],r['name'],r['outcome'].get('error'))


if __name__=='__main__':main()
