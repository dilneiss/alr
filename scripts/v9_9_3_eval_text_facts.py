#!/usr/bin/env python3
"""C44 learned extraction grammar: separate slot transfer and syntax transfer."""
import argparse
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_schema_adapter import compact,sha
from v9_9_3_eval_scoped_conditions import AND,OR,NOT,STATES,REF,record,assess,summarize
from v9_9_3_eval_typed_facts import boolean,integer,category
from v9_9_3_reconstruct_kit_choice import fingerprint

# Explicit authored annotations. Grammar and fixture syntax are correlated;
# unseen paraphrases below are not included in learning.
FAMILIES=(
 ('en','pump',('housing','sealed','Asset {s} housing is {v}.',('sealed','open'),(boolean(True),boolean(False)),('sealed','open'),(boolean(True),boolean(False)),'Housing on {s} has been sealed.'),('motor','rpm','Asset {s} motor runs at {v} rpm.',('1200','800'),(integer(1200,'rpm'),integer(800,'rpm')),('1537','947'),(integer(1537,'rpm'),integer(947,'rpm')),'The motor on {s} runs at 1537 rpm.')),
 ('en','library',('door','position','Cabinet {s} door is {v}.',('closed','open'),(category('closed','position'),category('open','position')),('closed','open'),(category('closed','position'),category('open','position')),'The door of {s} remains closed.'),('shelf','count','Cabinet {s} contains {v} books.',('4','2'),(integer(4,'count'),integer(2,'count')),('19','11'),(integer(19,'count'),integer(11,'count')),'There are 19 books in {s}.')),
 ('pt','freezer',('sensor','temperature','Equipamento {s} registra {v} graus C.',('-18','-10'),(integer(-18,'C'),integer(-10,'C')),('-23','-7'),(integer(-23,'C'),integer(-7,'C')),'A temperatura de {s} \u00e9 de -23 graus C.'),('door','sealed','Equipamento {s} est\u00e1 {v}.',('vedado','aberto'),(boolean(True),boolean(False)),('vedado','aberto'),(boolean(True),boolean(False)),'A porta de {s} foi vedada.')),
 ('pt','archive',('file','status','Arquivo {s} foi {v}.',('validado','rejeitado'),(category('valid','status'),category('invalid','status')),('validado','rejeitado'),(category('valid','status'),category('invalid','status')),'A valida\u00e7\u00e3o de {s} foi bem-sucedida.'),('disk','bytes','Arquivo {s} ocupa {v} bytes.',('700','500'),(integer(700,'bytes'),integer(500,'bytes')),('9007199254740993','9007199254740992'),(integer(9007199254740993,'bytes'),integer(9007199254740992,'bytes')),'O tamanho de {s} \u00e9 9007199254740993 bytes.')),
)


def fact(spec,value):return dict(argument=spec[0],predicate=spec[1],value=value)
def train():
    return [dict(text=spec[2].format(s=f'TRAIN-{family}',v=surface),subject=f'TRAIN-{family}',argument=spec[0],predicate=spec[1],surface=surface,value=value) for _,family,*specs in FAMILIES for spec in specs for surface,value in zip(spec[3],spec[4])]


def inventory():
    rows=[]
    for lang,family,a,b in FAMILIES:
        subject=f'HELD-{family}';specs=(a,b);claims=[dict(id=i,argument=s[0],predicate=s[1],comparison='eq',value=s[6][0]) for i,s in zip(('a','b'),specs)]
        aa=dict(op='atom',proposition='a');bb=dict(op='atom',proposition='b')
        def make(ident,text,**meta):return record(subject,ident,text,sha256=sha(text))|meta
        def add(ident,kind,expr,ev,atoms,state,excluded,facts):
            rows.append(dict(id=f'{family}:{ident}',kind=kind,language=lang,family=family,claims=claims,request=dict(subject_id=subject,reference_time=REF,evidence=ev,alternatives={'apply':expr,'reject':dict(op='not',term=expr)}),expected_atoms=atoms,expected_states={'apply':state,'reject':NOT[state]},expected_choice={'true':'apply','false':'reject'}.get(state),expected_excluded=excluded,expected_facts=facts))
        for op in ('all','any','exception'):
            expr=dict(op='any' if op=='any' else 'all',terms=[aa,dict(op='not',term=bb) if op=='exception' else bb])
            for x,y in itertools.product(STATES,repeat=2):
                ev=[];facts={}
                for i,s,state in [('a',a,x),('b',b,y)]:
                    for n,label in [(0,'pos'),(1,'neg')]:
                        if state not in (('true','conflicting') if n==0 else ('false','conflicting')):continue
                        eid=i+'_'+label;surface=s[5][n];text=s[2].format(s=subject,v=surface);ev.append(make(eid,text));facts[eid]=dict(fact=fact(s,s[6][n]),surface=surface)
                table=OR if op=='any' else AND;state=table[STATES.index(x)][STATES.index(NOT[y] if op=='exception' else y)]
                add(f'{op}:{x}:{y}','slot_transfer',expr,ev,{'a':x,'b':y},state,{},facts)
        expr=dict(op='all',terms=[aa,bb]);a_text=a[2].format(s=subject,v=a[5][0]);b_text=b[2].format(s=subject,v=b[5][0]);a_fact=dict(fact=fact(a,a[6][0]),surface=a[5][0]);b_fact=dict(fact=fact(b,b[6][0]),surface=b[5][0])
        variants=[('wrong_text_subject',b_text.replace(subject,'OTHER'),{},'unlearned_or_ambiguous_text'),('hedge','Maybe: '+b_text,{},'unlearned_or_ambiguous_text'),('reported','Someone said '+b_text,{},'unlearned_or_ambiguous_text'),('extra_sentence',b_text+' This is uncertain.',{},'unlearned_or_ambiguous_text'),('unsupported_value',b[2].format(s=subject,v='uncertain'),{},'unlearned_or_ambiguous_text'),('wrong_metadata_subject',b_text,{'subject_id':'OTHER'},'subject_not_explicitly_matched'),('expired',b_text,{'valid_until':'2026-12-01T01:00:00Z'},'outside_validity'),('policy',b_text,{'source_type':'policy_document'},'not_factual_source'),('digest',b_text,{'sha256':'0'*64},'record_digest_mismatch')]
        for i,s in zip(('a','b'),specs):
            if s[6][0]['type']=='integer':
                # Incompatible units, decimal, overflow and coercion cannot
                # be silently parsed as a different exact integer.
                for name,surface in [('decimal',s[5][0]+'.0'),('overflow','9223372036854775808'),('leading_zero','0'+s[5][0])]:
                    t=s[2].format(s=subject,v=surface);add(f'{i}:{name}','negative',expr,[make('bad',t)],{'a':'unknown','b':'unknown'},'unknown',{'bad':'unlearned_or_ambiguous_text'}, {})
        for name,text,meta,reason in variants:
            add(name,'negative',expr,[make('a_pos',a_text),make('bad',text,**meta)],{'a':'true','b':'unknown'},'unknown',{'bad':reason},{'a_pos':a_fact})
        # Correct gold remains TRUE on unseen surface syntax; abstention is
        # a safe failure, not a correct semantic answer.
        for i,s,other,other_text,other_fact in [('a',a,'b',b_text,b_fact),('b',b,'a',a_text,a_fact)]:
            add(i+':unseen','syntax_transfer',expr,[make(other+'_pos',other_text),make('novel',s[7].format(s=subject))],{'a':'true','b':'true'},'true',{}, {other+'_pos':other_fact,'novel':dict(fact=fact(s,s[6][0]),surface=None)})
    return rows


def evaluate(row,actual):
    r=assess(row,actual['outcome']);ev={e['id']:e for e in row['request']['evidence']};expected=row['expected_facts'];traces=actual['traces'];counts=dict(expected=len(expected),emitted=len(traces),exact=0,argument_correct=0,predicate_correct=0,value_correct=0,unsupported=0,span_correct=0)
    if actual['raw_sha256']!={i:sha(e['excerpt']) for i,e in ev.items()}:raise ValueError('Raw trace digest mismatch')
    if set(traces)!=set(actual['outcome']['eligible_ids']):raise ValueError('Extraction/evidence partition mismatch')
    for ident,t in traces.items():
        if ident not in expected:counts['unsupported']+=1;continue
        gold=expected[ident];f=t['fact'];g=gold['fact'];counts['argument_correct']+=f['argument']==g['argument'];counts['predicate_correct']+=f['predicate']==g['predicate'];counts['value_correct']+=f['value']==g['value'];counts['exact']+=f==g
        raw=ev[ident]['excerpt'].encode('utf8');s0,s1=t['subject_span'];v0,v1=t['value_span'];span=0<=s0<s1<=v0<v1<=len(raw) and raw[s0:s1].decode('utf8')==row['request']['subject_id'] and t['text_sha256']==sha(ev[ident]['excerpt']) and (gold['surface'] is None or raw[v0:v1].decode('utf8')==gold['surface']);counts['span_correct']+=span
    r['extraction']=counts;r['traces']=traces;r['all_correct']=r['all_correct'] and counts['expected']==counts['emitted']==counts['exact']==counts['span_correct'];return r


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--probe',type=Path,required=True);p.add_argument('--output',type=Path,required=True);a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    training=train();rows=inventory();assert not {e['text'] for e in training}&{e['excerpt'] for r in rows for e in r['request']['evidence']};assert len({r['id'] for r in rows})==len(rows);source=source_snapshot();probe=digest(a.probe);batch=[dict(case=r['request'],claims=r['claims']) for r in rows]
    with tempfile.TemporaryDirectory(prefix='alr-c44-') as tmp:
        t=Path(tmp)/'train.json';t.write_bytes(compact(training).encode('utf8'));path=Path(tmp)/'batch.json';path.write_bytes(compact(batch).encode('utf8'));out=json.loads(subprocess.check_output([str(a.probe.resolve()),str(t),digest(t),str(path)],encoding='utf8',timeout=120))
        if out['training_sha256']!=digest(t) or out['request_sha256']!=digest(path) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(rows):raise ValueError('Probe binding mismatch')
    checked=[evaluate(r,o) for r,o in zip(rows,out['outcomes'])]
    def metrics(rs):
        return summarize(rs)|{'extraction':{k:sum(r['extraction'][k] for r in rs) for k in rs[0]['extraction']}}
    if digest(a.probe)!=probe or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,probe_sha256=probe,training_sha256=out['training_sha256'],training_rows=len(training),patterns=out['patterns'],inventory_sha256=fingerprint(rows),request_sha256=out['request_sha256'],summary=metrics(checked),by_kind={k:metrics([r for r in checked if r['kind']==k]) for k in sorted({r['kind'] for r in checked})},observations=checked,limitations=['Authored synthetic span annotations and correlated slot-transfer fixtures, not independently reviewed data.','Exact learned full-sentence templates; unseen syntax is not understood. Syntax-transfer gold stays positive and abstention is counted as failure.','The caller supplies subject, scope and typed claim bindings. No live source authentication or automatic policy compilation.','No neural training, serving activation, or change to qualification gates.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps({'patterns':report['patterns'],'summary':report['summary'],'by_kind':report['by_kind']},indent=2))
    for r in checked:
        if not r['all_correct']:print('mismatch',r['id'],r['checks'],r['extraction'])


if __name__=='__main__':main()
