#!/usr/bin/env python3
"""C45: frozen encoder prototype transfer, with literal span constraints.

The C44 training bytes are unchanged. The fixed similarity and margin are
not selected using any evaluation rows. Compare exact and hybrid extraction,
including same-value distractors from distinct arguments or predicates.
"""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_schema_adapter import compact,sha
from v9_9_3_eval_scoped_conditions import NOT,REF,record,assess,summarize
from v9_9_3_eval_text_facts import FAMILIES,train,inventory as prior_inventory,fact
from v9_9_3_reconstruct_kit_choice import fingerprint

# Separate authored constructions. Each tuple supplies a factual affirmative,
# an alternate observed value, and a different field with the same surface.
CONSTRUCTIONS=(
    ('On {s} the housing remains {v}.','The package for {s} remains {v}.','The housing of {s} is {v}.'),
    ('The motor of {s} spins at {v} rpm.','The spare motor of {s} spins at {v} rpm.','{v} rpm is the motor speed of {s}.'),
    ('On {s} the door remains {v}.','The drawer of {s} remains {v}.','The door on {s} is {v}.'),
    ('A total of {v} books is stored in {s}.','The nearby cabinet beside {s} contains {v} books.','Inside {s} there are {v} books.'),
    ('O sensor de {s} indica {v} graus C.','O sensor externo ao lado de {s} indica {v} graus C.','Em {s} a leitura registra {v} graus C.'),
    ('O equipamento {s} permanece {v}.','O pacote ao lado de {s} permanece {v}.','Em {s} o equipamento est\u00e1 {v}.'),
    ('O arquivo {s} consta como {v}.','O pedido associado a {s} consta como {v}.','Na confer\u00eancia o arquivo {s} aparece como {v}.'),
    ('O arquivo {s} tem tamanho de {v} bytes.','A c\u00f3pia tempor\u00e1ria de {s} tem {v} bytes.','{v} bytes correspondem ao tamanho de {s}.'),
)


def fresh_inventory():
    rows=[]
    for (lang,family,*specs),templates in zip(FAMILIES,zip(CONSTRUCTIONS[::2],CONSTRUCTIONS[1::2])):
        for i,(s,(first,other,second)) in enumerate(zip(specs,templates)):
            subject=f'NEW-{family}';surface=s[5][0];alternate=s[5][1];claim=dict(id='field',argument=s[0],predicate=s[1],comparison='eq',value=s[6][0]);atom=dict(op='atom',proposition='field')
            def add(name,text,state,value=None,span=None):
                e=record(subject,'obs',text,sha256=sha(text));facts={} if value is None else {'obs':dict(fact=fact(s,value),surface=span)}
                rows.append(dict(id=f'{family}:{i}:{name}',kind='fresh_positive' if facts else 'fresh_negative',language=lang,family=family,claims=[claim],request=dict(subject_id=subject,reference_time=REF,evidence=[e],alternatives={'apply':atom,'reject':dict(op='not',term=atom)}),expected_atoms={'field':state},expected_states={'apply':state,'reject':NOT[state]},expected_choice={'true':'apply','false':'reject'}.get(state),expected_excluded={} if facts else {'obs':'unlearned_or_ambiguous_text'},expected_facts=facts))
            pos=first.format(s=subject,v=surface)
            add('new_syntax',pos,'true',s[6][0],surface)
            add('alternate_value',first.format(s=subject,v=alternate),'false',s[6][1],alternate)
            add('another_syntax',second.format(s=subject,v=surface),'true',s[6][0],surface)
            add('different_field',other.format(s=subject,v=surface),'unknown')
            add('hedge',('Perhaps ' if lang=='en' else 'Talvez ')+pos,'unknown')
            add('historical',('Yesterday ' if lang=='en' else 'Ontem ')+pos,'unknown')
            add('other_subject',pos.replace(subject,'OTHER-ID'),'unknown')
            add('reported',('Someone reported that ' if lang=='en' else 'Algu\u00e9m informou que ')+pos,'unknown')
    return rows


def evaluate(row,actual):
    r=assess(row,actual['outcome']);ev={e['id']:e for e in row['request']['evidence']};expected=row['expected_facts'];traces=actual['traces']
    counts=dict(expected=len(expected),emitted=len(traces),exact=0,argument_correct=0,predicate_correct=0,value_correct=0,unsupported=0,span_correct=0,semantic_emitted=0,semantic_exact=0)
    if actual['raw_sha256']!={i:sha(e['excerpt']) for i,e in ev.items()} or set(traces)!=set(actual['outcome']['eligible_ids']):raise ValueError('Trace binding mismatch')
    for ident,t in traces.items():
        raw=ev[ident]['excerpt'].encode('utf8');s0,s1=t['subject_span'];v0,v1=t['value_span'];surface=raw[v0:v1].decode('utf8')
        grounded=0<=s0<s1<=len(raw) and 0<=v0<v1<=len(raw) and (s1<=v0 or v1<=s0) and raw[s0:s1].decode('utf8')==row['request']['subject_id'] and t['text_sha256']==sha(ev[ident]['excerpt'])
        if not grounded:raise ValueError('Invalid literal span')
        sem='semantic_similarity' in t;counts['semantic_emitted']+=sem
        if ident not in expected:counts['unsupported']+=1;continue
        gold=expected[ident];f=t['fact'];g=gold['fact'];counts['argument_correct']+=f['argument']==g['argument'];counts['predicate_correct']+=f['predicate']==g['predicate'];counts['value_correct']+=f['value']==g['value'];counts['exact']+=f==g;counts['semantic_exact']+=sem and f==g;counts['span_correct']+=gold['surface'] is None or surface==gold['surface']
    r['extraction']=counts;r['traces']=traces;r['all_correct']=r['all_correct'] and counts['expected']==counts['emitted']==counts['exact']==counts['span_correct'];return r


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','candidate','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={k:getattr(a,k).resolve() for k in ('probe','candidate','control')};hashes={k:digest(v) for k,v in paths.items()};source=source_snapshot();training=train();prior=prior_inventory();fresh=fresh_inventory();rows=prior+fresh;control=json.loads(paths['control'].read_bytes())
    if control['training_sha256']!=sha(compact(training)) or control['inventory_sha256']!=fingerprint(prior) or control['formal_qualification']:raise ValueError('Control mismatch')
    assert not {e['text'] for e in training}&{e['excerpt'] for r in rows for e in r['request']['evidence']};assert len({r['id'] for r in rows})==len(rows)
    def run(model):
        with tempfile.TemporaryDirectory(prefix='alr-c45-') as tmp:
            t=Path(tmp)/'train.json';t.write_bytes(compact(training).encode('utf8'));path=Path(tmp)/'batch.json';path.write_bytes(compact([dict(case=r['request'],claims=r['claims']) for r in rows]).encode('utf8'));cmd=[str(paths['probe']),str(t),digest(t),str(path)]+([str(paths['candidate'])] if model else []);out=json.loads(subprocess.check_output(cmd,encoding='utf8',timeout=180))
            if out['training_sha256']!=digest(t) or out['request_sha256']!=digest(path) or out['candidate_sha256']!=(hashes['candidate'] if model else None) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(rows):raise ValueError('Probe binding mismatch')
            return [evaluate(r,o) for r,o in zip(rows,out['outcomes'])]
    lexical=run(False);hybrid=run(True)
    if [(r['outcome'],r['traces']) for r in lexical[:len(prior)]]!=[(r['outcome'],r['traces']) for r in control['observations']]:raise ValueError('C44 exact replay drift')
    def metrics(rs):return summarize(rs)|{'extraction':{k:sum(r['extraction'][k] for r in rs) for k in rs[0]['extraction']}}
    outputs={}
    for name,obs in [('exact',lexical),('hybrid',hybrid)]:
        outputs[name]=dict(summary=metrics(obs),by_kind={k:metrics([r for r in obs if r['kind']==k]) for k in sorted({r['kind'] for r in obs})},observations=obs);print(name,outputs[name]['by_kind'],flush=True)
    transitions=dict(recovered=sum(not x['all_correct'] and y['all_correct'] for x,y in zip(lexical,hybrid)),regressed=sum(x['all_correct'] and not y['all_correct'] for x,y in zip(lexical,hybrid)))
    if any(digest(v)!=hashes[k] for k,v in paths.items()) or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,input_sha256=hashes,training_sha256=control['training_sha256'],prior_inventory_sha256=control['inventory_sha256'],fresh_inventory_sha256=fingerprint(fresh),operating_points=dict(min_similarity=.60,min_margin=.08),outputs=outputs,paired_transitions=transitions,limitations=['Fixed exploratory similarity/margin; no new neural weight training or calibrated acceptance. Prototypes learned only from the 16 existing C44 span annotations.','Literal value and subject constraints do not prove argument or predicate identity. New constructions are synthetic and share the C44 fields.','Unsupported surfaces and units intentionally abstain. Exact C44 replay is required.','Debug probe, no latency or serving change, independent human review or qualification.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('paired',transitions)


if __name__=='__main__':main()
