#!/usr/bin/env python3
"""C43: cross-process SQLite replay tests with synthetic C42 envelopes."""
import argparse
import copy
import json
import sqlite3
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_schema_adapter import SCHEMA, compact, inventory, assess_adapter
from v9_9_3_eval_authenticated_records import CONFIG, KEY, NOW, SCHEMA_SHA, signed, inventory_sessions, assess_step, tag


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--probe',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    probe=digest(a.probe);source=source_snapshot();binary=str(a.probe.resolve());checks=[];observations=[]
    base=next(r for r in inventory() if r['id']=='locked-free_bytes:all:true:true')
    with tempfile.TemporaryDirectory(prefix='alr-c43-') as tmp:
        root=Path(tmp);schema=root/'schema.json';schema.write_bytes(compact(SCHEMA).encode('utf8'))
        def run(label,db,steps,mode='open',capacity=1024,override=None,fail_open=False):
            config=root/(label+'.config.json');path=root/(label+'.steps.json')
            config.write_text(compact(CONFIG|dict(key_hex=KEY.hex(),capacity=capacity)|(override or {})),encoding='utf8');path.write_text(compact(steps),encoding='utf8')
            proc=subprocess.run([binary,str(schema),str(config),str(path),str(db),mode],capture_output=True,encoding='utf8',timeout=60)
            if fail_open:
                if proc.returncode==0 or proc.stdout.strip():raise ValueError('Invalid ledger opened: '+label)
                return dict(error=proc.stderr.strip(),exit_code=proc.returncode)
            if proc.returncode:raise RuntimeError(label+': '+proc.stderr)
            out=json.loads(proc.stdout)
            if out['request_sha256']!=digest(path) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(steps):raise ValueError('Probe binding failure')
            return out['outcomes']
        def check(name,ok,detail=None):
            checks.append(dict(name=name,correct=bool(ok),detail=detail))
            print(name,'PASS' if ok else 'FAIL',flush=True)
        def accepted(out):
            return out['accepted'] and not out['result']['adapter']['outcome']['action_authorized'] and assess_adapter(base,out['result']['adapter'],SCHEMA_SHA)['all_correct']
        def rejected(out,reason):return not out['accepted'] and 'result' not in out and reason in out['error']
        # Re-run the entire C42 suite through a fresh durable store per session.
        for i,s in enumerate(inventory_sessions()):
            db=root/f'c42-{i}.sqlite';steps=[x['step'] for x in s['steps']]
            results=run(f'c42-{i}',db,steps,'create',s['capacity'])
            for exp,actual in zip(s['steps'],results):
                observations.append(dict(session=s['name'],name=exp['name'],correct=assess_step(exp,actual),outcome=actual))
        check('c42_contract_retention',len(observations)==204 and all(r['correct'] for r in observations),{'steps':len(observations),'correct':sum(r['correct'] for r in observations)})
        db=root/'restart.sqlite';first=signed(base,'first');new=signed(base,'new')
        check('initial_commit',accepted(run('init',db,[first],'create')[0]))
        check('restart_replay',rejected(run('restart',db,[first])[0],'replayed nonce'))
        check('restart_new_batch',accepted(run('new',db,[new])[0]))
        check('existing_ledger_not_replaced',bool(run('recreate',db,[new],'create',fail_open=True)))
        check('missing_ledger_not_recreated',bool(run('missing',root/'missing.sqlite',[new],fail_open=True)) and not (root/'missing.sqlite').exists())
        for field,value in [('tenant','tenant-b'),('source','source-b'),('key_id','key-v2'),('capacity',999)]:
            check('ledger_binding_'+field,bool(run('binding-'+field,db,[new],override={field:value},fail_open=True)))
        # The first insertion of a mixed batch is new; the second collides.
        # Rollback must undo the first insertion as well.
        mixed=signed(base,'mixed');mixed['input']['envelopes'][1]=copy.deepcopy(first['input']['envelopes'][1]);mixed['input']['envelopes'][0]['nonce']='aaa-new';mixed['input']['envelopes'][0]['mac_hex']=tag(mixed['input']['envelopes'][0]);retry=signed(base,'retry');retry['input']['envelopes'][0]=copy.deepcopy(mixed['input']['envelopes'][0])
        check('mixed_replay_rollback',rejected(run('mixed',db,[mixed])[0],'replayed nonce') and accepted(run('mixed-retry',db,[retry])[0]))
        # Independent process races on the same SQLite file. Both use the
        # same envelopes; exactly one process may return a decision.
        race=root/'race.sqlite';run('race-init',race,[signed(base,'setup')],'create')
        races=[]
        for i in range(12):
            step=signed(base,f'race{i}')
            with ThreadPoolExecutor(max_workers=2) as pool:
                fs=[pool.submit(run,f'race-{i}-{j}',race,[step]) for j in range(2)]
                outs=[f.result()[0] for f in fs]
            races.append(dict(accepted=sum(accepted(o) for o in outs),rejected=sum(rejected(o,'replayed nonce') for o in outs)))
        check('concurrent_process_races',all(r=={'accepted':1,'rejected':1} for r in races),races)
        # Capacity is shared and persistent, with expiry at the exact boundary.
        cap=root/'capacity.sqlite';early=signed(base,'cap',ttl=5);later=signed(base,'later',now=NOW+5);old=copy.deepcopy(early);old['now']=NOW+5;old['input']['request']['case']['reference_time']=later['input']['request']['case']['reference_time']
        check('persistent_capacity',accepted(run('cap-init',cap,[early],'create',2)[0]) and rejected(run('cap-full',cap,[signed(base,'other')],capacity=2)[0],'replay capacity exhausted'))
        check('persistent_expiry',accepted(run('cap-expire',cap,[later],capacity=2)[0]))
        check('persistent_clock_rollback',rejected(run('cap-rollback',cap,[signed(base,'back',now=NOW+4)],capacity=2)[0],'clock rollback'))
        check('expired_envelope_after_restart',rejected(run('cap-expired',cap,[old],capacity=2)[0],'envelope outside freshness window'))
        # A separate SQLite client dies with an uncommitted write. This tests
        # recovery of the ledger, not a crash injected inside Rust commit().
        crash=root/'crash.sqlite';run('crash-init',crash,[signed(base,'setup')],'create')
        code="import sqlite3,sys,time;c=sqlite3.connect(sys.argv[1]);c.execute('BEGIN IMMEDIATE');c.execute('INSERT INTO replay_nonce VALUES (?,?)',('crash:0',int(sys.argv[2])));print('staged',flush=True);time.sleep(60)"
        proc=subprocess.Popen([sys.executable,'-u','-c',code,str(crash),str(NOW+120)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        try:
            if proc.stdout.readline().strip()!='staged':raise RuntimeError('Crash fixture did not stage write')
        finally:
            proc.kill();proc.communicate(timeout=10)
        check('uncommitted_writer_crash_recovery',accepted(run('crash-retry',crash,[signed(base,'crash')])[0]))
        with closing(sqlite3.connect(crash)) as conn:
            check('sqlite_integrity',conn.execute('PRAGMA integrity_check').fetchone()==('ok',))
        corrupt=root/'corrupt.sqlite';corrupt.write_bytes(b'not a database')
        check('corrupt_ledger_fail_closed',bool(run('corrupt',corrupt,[new],fail_open=True)))
    if digest(a.probe)!=probe or source_snapshot()!=source:raise ValueError('Inputs changed')
    summary=dict(checks=len(checks),passed=sum(r['correct'] for r in checks),c42_steps=len(observations),c42_correct=sum(r['correct'] for r in observations),race_pairs=len(races),race_unexpected_accepts=sum(max(0,r['accepted']-1) for r in races))
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,probe_sha256=probe,schema_sha256=SCHEMA_SHA,summary=summary,checks=checks,c42_observations=observations,limitations=['Local SQLite WAL with FULL synchronous mode; no distributed or network-filesystem guarantee.','Trusted ledger provisioning and file protection are required; malicious deletion, copying or rollback of database files is not prevented.','Crash fixture terminates an independent SQLite writer before commit, not a Rust process during commit or a power failure.','Nonce commitment precedes response delivery, so a lost response can consume the nonce. No exactly-once external action claim.','Synthetic key and controlled clock; no production authorization or semantic accuracy claim.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(summary,indent=2))
    if summary['passed']!=summary['checks']:raise SystemExit(1)


if __name__=='__main__':main()
