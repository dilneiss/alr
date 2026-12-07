#!/usr/bin/env python3
"""C56: paired premise-level dual-hypothesis text shadow diagnostics.

No fitting or threshold search. Explicit opposites are authored policy
annotations. Fresh scenarios and C55 composition controls are development
data, not independent qualification. The typed authority is never invoked.
"""
import argparse
import collections
import itertools
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_guarded_choice import FAMILIES as CONTROL_FAMILIES, STATES, NOW, atom, compact, evidence, expected, record, sha
from v9_9_3_reconstruct_kit_choice import fingerprint


FRESH_FAMILIES=(
    ('ceramic_kiln','en',('The kiln door is locked.','The firing chamber has been secured.','The kiln door is not locked.','The kiln door remains unlocked.','The kiln door might be locked.'),('The clay is dry.','No moisture remains in the clay.','The clay is not dry.','The clay remains damp.','The clay may be dry.')),
    ('instrument_case','en',('The latch is engaged.','The clasp has snapped into place.','The latch is not engaged.','The clasp is disengaged.','The latch might be engaged.'),('The padding is intact.','The protective lining has no damage.','The padding is not intact.','The protective lining is torn.','The padding may be intact.')),
    ('greenhouse','en',('The vent is open.','The ventilation opening is unobstructed.','The vent is not open.','The ventilation opening is shut.','The vent might be open.'),('The tank is full.','The reservoir contains its full capacity.','The tank is not full.','The reservoir is only partly filled.','The tank may be full.')),
    ('oficina_relogios','pt',('A mola está tensionada.','A mola acumulou tensão.','A mola não está tensionada.','A mola está relaxada.','A mola talvez esteja tensionada.'),('A tampa está fechada.','A cobertura foi fechada.','A tampa não está fechada.','A cobertura permanece aberta.','A tampa talvez esteja fechada.')),
    ('ateliê_costura','pt',('A linha está instalada.','A máquina recebeu a linha.','A linha não está instalada.','A máquina está sem linha.','A linha talvez esteja instalada.'),('O tecido está alinhado.','O pano foi colocado em alinhamento.','O tecido não está alinhado.','O pano está desalinhado.','O tecido talvez esteja alinhado.')),
    ('sala_projecao','pt',('A lente está limpa.','A superfície óptica está sem sujeira.','A lente não está limpa.','A superfície óptica está suja.','A lente talvez esteja limpa.'),('A tela está estendida.','A superfície de projeção foi aberta.','A tela não está estendida.','A superfície de projeção permanece recolhida.','A tela talvez esteja estendida.')),
)


def inventory(families, partition):
    rows=[]
    for family,language,a,b in families:
        for compound in (False,True):
            mode='compound' if compound else 'independent';terms=(a,b)
            alternatives={'first':{'op':'any','terms':[atom(a[0]),atom(b[0])]} if compound else atom(a[0]),'second':{'op':'not','term':atom(a[0])} if compound else atom(b[0])}
            contrasts=[dict(proposition=t[0],opposite=t[2]) for t in terms]
            for states in itertools.product(STATES,repeat=2):
                for variant in range(2):
                    _,text=evidence(family,states,terms,variant)
                    choice,_=expected(states,compound)
                    rows.append(dict(id=f'{family}:{mode}:{states[0]}:{states[1]}:{variant}',partition=partition,family=family,language=language,kind='paraphrase' if variant else 'exact',expected_choice=choice,expected_atoms=dict(zip((a[0],b[0]),states)),contrasts=contrasts,request=dict(subject_id=family,reference_time=NOW,evidence=text,alternatives=alternatives)))
            if compound or partition=='control':continue
            for kind,extra in [('quoted',{}),('hedged',{}),('wrong_subject',{'subject_id':'other'}),('expired',{'valid_until':'2026-12-06T01:00:00Z'}),('untrusted',{'trust_tier':'untrusted'}),('policy_source',{'source_type':'policy_document'})]:
                text=[record(family,'a_yes',a[0],'inspection_record')]
                negative=b[2];negative='"'+negative+'"' if kind=='quoted' else b[4] if kind=='hedged' else negative
                text.append(record(family,'b_bad',negative,'inspection_record',**extra))
                rows.append(dict(id=f'{family}:scope:{kind}',partition=partition,family=family,language=language,kind=kind,expected_choice=None,expected_atoms={a[0]:'true',b[0]:'unknown'},contrasts=contrasts,request=dict(subject_id=family,reference_time=NOW,evidence=text,alternatives=alternatives)))
    return rows


def assess(row,raw,method):
    contrast=method.startswith('contrast_');o=raw['outcome'] if contrast else raw
    actual=raw['guarded_choice'] if contrast else o['diagnostic_choice']
    if not o['research_only'] or o['formal_qualification'] or o['action_authorized']:raise ValueError('Unsafe output')
    eligible=set(o['eligible_ids']);excluded=set(o['excluded']);evidence_ids={r['id'] for r in row['request']['evidence']}
    if eligible&excluded or eligible|excluded!=evidence_ids:raise ValueError('Evidence partition mismatch')
    if set(o['atoms'])!=set(row['expected_atoms']):raise ValueError('Atom inventory mismatch')
    atoms=[]
    for p,state in row['expected_atoms'].items():
        trace=o['atoms'][p];actual_state=trace['state'];support=set(trace['support_ids']);refute=set(trace['contradiction_ids'])
        if not support|refute<=eligible or not set(trace.get('semantic_fallback_ids',[]))<=support|refute:raise ValueError('Unattributed vote')
        if contrast:
            votes=raw['votes'][p]
            if {v['evidence_id'] for v in votes}!=eligible or len(votes)!=len(eligible):raise ValueError('Vote inventory mismatch')
            if support!={v['evidence_id'] for v in votes if v['state'] in ('true','conflicting')} or refute!={v['evidence_id'] for v in votes if v['state'] in ('false','conflicting')}:raise ValueError('Trace mismatch')
        atoms.append(dict(proposition=p,expected=state,actual=actual_state))
    return dict(id=row['id'],partition=row['partition'],family=row['family'],kind=row['kind'],language=row['language'],expected_choice=row['expected_choice'],actual_choice=actual,choice_correct=actual==row['expected_choice'],wrong_choice=actual is not None and actual!=row['expected_choice'],correct_resolution=actual is not None and actual==row['expected_choice'],atoms=atoms,outcome=raw)


def summarize(rows):
    atoms=[a for r in rows for a in r['atoms']]
    return dict(rows=len(rows),expected_resolved=sum(r['expected_choice'] is not None for r in rows),correct_choice=sum(r['choice_correct'] for r in rows),wrong_choice=sum(r['wrong_choice'] for r in rows),correct_resolution=sum(r['correct_resolution'] for r in rows),atoms=len(atoms),correct_atoms=sum(a['expected']==a['actual'] for a in atoms),unknown_atoms_incorrectly_settled=sum(a['expected']=='unknown' and a['actual']!='unknown' for a in atoms),conflicting_atoms_missed=sum(a['expected']=='conflicting' and a['actual']!='conflicting' for a in atoms),transitions=dict(collections.Counter(a['expected']+'->'+a['actual'] for a in atoms)))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('probe','base','control','output'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();source=source_snapshot();hashes={k:sha(getattr(a,k).read_bytes()) for k in ('probe','base','control')};control=json.loads(a.control.read_bytes())
    if control['base_sha256']!=hashes['base'] or control['formal_qualification']:raise ValueError('Invalid C55 control')
    rows=inventory(CONTROL_FAMILIES,'control')+inventory(FRESH_FAMILIES,'fresh')
    if len({r['id'] for r in rows})!=len(rows):raise ValueError('Duplicate ID')
    with tempfile.TemporaryDirectory(prefix='alr-c56-') as tmp:
        path=Path(tmp)/'batch.json'
        def run(batch):
            path.write_bytes(compact([{k:r[k] for k in ('id','request','contrasts')} for r in batch]).encode())
            out=json.loads(subprocess.check_output([str(a.probe.resolve()),str(path),str(a.base.resolve())],timeout=300))
            if out['request_sha256']!=sha(path.read_bytes()) or out['candidate_sha256']!=hashes['base'] or out['source_snapshot']!=source or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or set(out['outcomes'])!={r['id'] for r in batch}:raise ValueError('Probe binding mismatch')
            return out['outcomes']
        output=run(rows)
        reversed_rows=[{**r,'request':{**r['request'],'evidence':list(reversed(r['request']['evidence']))},'contrasts':list(reversed(r['contrasts']))} for r in rows]
        if output!=run(reversed_rows):raise ValueError('Evidence/contrast order affects result')
    result={}
    for method in ('lexical','hybrid','contrast_lexical','contrast_hybrid'):
        observations=[assess(r,output[r['id']][method],method) for r in rows]
        # Verify old shadow observations exactly, without crediting changes
        # to C55's authoritative typed path or its separate scope tests.
        if method in ('lexical','hybrid'):
            previous={r['id']:r['outcome']['text_shadow'] for r in control['outputs'][method]['observations'] if r['kind'] in ('exact','paraphrase')}
            for r in observations:
                if r['partition']=='control' and r['outcome']!=previous[r['id']]:raise ValueError('C55 shadow control drift '+r['id'])
        result[method]=dict(summary={k:summarize([r for r in observations if r['partition']==k]) for k in ('control','fresh')},by_kind={k:summarize([r for r in observations if r['partition']=='fresh' and r['kind']==k]) for k in sorted({r['kind'] for r in observations if r['partition']=='fresh'})},observations=observations)
        print(method,{k:{i:v for i,v in s.items() if i!='transitions'} for k,s in result[method]['summary'].items()},flush=True)
    if source_snapshot()!=source or any(sha(getattr(a,k).read_bytes())!=v for k,v in hashes.items()):raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,input_sha256=hashes,inventory_sha256=fingerprint(rows),order_invariant=True,legacy_control_equal=True,outputs=result,limitations=['Explicit counterpropositions are supplied by the author; their logical complement relation is not independently proven.','Authored bilingual synthetic cases share observations across compositions and are not independent qualification.','Single-clause factuality and dual NLI agreement are heuristic, not proof. No serving or typed-authority modification, no production performance claim.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')


if __name__=='__main__':main()
