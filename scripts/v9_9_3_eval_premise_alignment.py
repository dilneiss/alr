#!/usr/bin/env python3
"""C57: fit separate matching and polarity heads, test disjoint families.

Fixed training recipe and margins. C56 controls and fresh report labels are
not passed to the fitter. These synthetic cases are not qualification.
"""
import argparse
import collections
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_contrastive_conditions import CONTROL_FAMILIES, FRESH_FAMILIES, inventory, assess, summarize
from v9_9_3_eval_guarded_choice import NOW, atom, compact, record, sha
from v9_9_3_reconstruct_kit_choice import fingerprint


# canonical, paraphrase, explicit negation, opposite paraphrase, hedge,
# unrelated observation mentioning the same object (hard negative).
FIT=(
    ('fountain','en',('The pump is active.','The pump is circulating water.','The pump is not active.','The pump has stopped running.','The pump might be active.','The pump has a metal housing.'),('The basin is clean.','The basin contains no debris.','The basin is not clean.','The basin contains dirt.','The basin may be clean.','The basin is circular.')),
    ('telescope_mount','en',('The mount is level.','The mount sits horizontally.','The mount is not level.','The mount is tilted.','The mount might be level.','The mount is black.'),('The motor is powered.','The motor receives electricity.','The motor is not powered.','The motor has lost power.','The motor may be powered.','The motor is cylindrical.')),
    ('ship_model','en',('The hull is intact.','The hull has no cracks.','The hull is not intact.','The hull is cracked.','The hull might be intact.','The hull is blue.'),('The mast is upright.','The mast stands vertically.','The mast is not upright.','The mast is leaning sideways.','The mast may be upright.','The mast is wooden.')),
    ('acoustic_booth','en',('The panel is fixed.','The panel is firmly attached.','The panel is not fixed.','The panel has come loose.','The panel may be fixed.','The panel is rectangular.'),('The cable is connected.','The cable is plugged in.','The cable is not connected.','The cable is unplugged.','The cable might be connected.','The cable is red.')),
    ('oficina_bonecos','pt',('A junta está firme.','A articulação permanece estável.','A junta não está firme.','A articulação está frouxa.','A junta talvez esteja firme.','A junta é de metal.'),('A tinta está seca.','A camada de tinta secou.','A tinta não está seca.','A camada de tinta permanece molhada.','A tinta talvez esteja seca.','A tinta é azul.')),
    ('maquete_ferroviaria','pt',('O trilho está livre.','A passagem pelo trilho está desobstruída.','O trilho não está livre.','O trilho está bloqueado.','O trilho talvez esteja livre.','O trilho é de aço.'),('A locomotiva está parada.','A locomotiva permanece imóvel.','A locomotiva não está parada.','A locomotiva está em movimento.','A locomotiva talvez esteja parada.','A locomotiva é vermelha.')),
    ('oficina_mosaico','pt',('A placa está nivelada.','A placa está em posição horizontal.','A placa não está nivelada.','A placa está inclinada.','A placa talvez esteja nivelada.','A placa é quadrada.'),('A cola está endurecida.','O adesivo ficou sólido.','A cola não está endurecida.','O adesivo permanece líquido.','A cola talvez esteja endurecida.','A cola é branca.')),
    ('aula_cartografia','pt',('O mapa está atualizado.','O mapa contém a revisão mais recente.','O mapa não está atualizado.','O mapa está desatualizado.','O mapa talvez esteja atualizado.','O mapa é grande.'),('A legenda está visível.','A legenda apresenta boa visibilidade.','A legenda não está visível.','A legenda está oculta.','A legenda talvez esteja visível.','A legenda usa símbolos.')),
)

REPORT=(
    ('paper_press','en',('The roller is aligned.','The roller sits on its correct axis.','The roller is not aligned.','The roller is off axis.','The roller might be aligned.','The roller is made of steel.'),('The sheet is flat.','The sheet has no bends.','The sheet is not flat.','The sheet is wrinkled.','The sheet may be flat.','The sheet is yellow.')),
    ('model_bridge','en',('The joint is welded.','The joint has been joined by welding.','The joint is not welded.','The joint remains unwelded.','The joint might be welded.','The joint is silver.'),('The deck is supported.','The deck rests on its supports.','The deck is not supported.','The deck hangs without support.','The deck may be supported.','The deck is painted green.')),
    ('oficina_vitrais','pt',('O vidro está encaixado.','O vidro ocupa corretamente a moldura.','O vidro não está encaixado.','O vidro saiu do encaixe.','O vidro talvez esteja encaixado.','O vidro é amarelo.'),('O suporte está estável.','A base permanece firme.','O suporte não está estável.','A base está instável.','O suporte talvez esteja estável.','O suporte é de ferro.')),
    ('bancada_encadernar','pt',('A capa está colada.','A capa está presa pelo adesivo.','A capa não está colada.','A capa está solta.','A capa talvez esteja colada.','A capa é vermelha.'),('A costura está íntegra.','Os pontos permanecem intactos.','A costura não está íntegra.','Os pontos estão rompidos.','A costura talvez esteja íntegra.','A costura usa linha branca.')),
)


def training():
    rows=[]
    for family,_,a,b in FIT:
        for own,other in ((a,b),(b,a)):
            for i in (0,1,2,3,5):
                label='support' if i<2 else 'refute' if i<4 else 'unrelated'
                rows.append(dict(family=family,proposition=own[0],opposite=own[2],evidence=own[i],label=label))
            for i in (0,1,2,3,5):rows.append(dict(family=family,proposition=own[0],opposite=own[2],evidence=other[i],label='unrelated'))
    return rows


def cases():
    rows=inventory(CONTROL_FAMILIES,'control')+inventory(FRESH_FAMILIES,'fresh')
    rows+=inventory([(f,l,a[:5],b[:5]) for f,l,a,b in REPORT],'report')
    for family,language,a,b in REPORT:
        for polarity in (0,2):
            # Same-subject neutral observation must not settle the rival.
            rows.append(dict(id=f'{family}:neutral:{polarity}',partition='report',family=family,language=language,kind='same_subject_neutral',expected_choice=None,expected_atoms={a[0]:'true' if polarity==0 else 'false',b[0]:'unknown'},contrasts=[dict(proposition=t[0],opposite=t[2]) for t in (a,b)],request=dict(subject_id=family,reference_time=NOW,evidence=[record(family,'a_yes' if polarity==0 else 'a_no',a[polarity],'inspection_record'),record(family,'b_neutral',b[5],'inspection_record')],alternatives={'first':atom(a[0]),'second':atom(b[0])})))
    fit=training();fit_text={x[k] for x in fit for k in ('proposition','opposite','evidence')};eval_text={t for r in rows for t in [*(c['proposition'] for c in r['contrasts']),*(c['opposite'] for c in r['contrasts']),*(e['excerpt'] for e in r['request']['evidence'])]}
    if {x['family'] for x in fit}&{r['family'] for r in rows} or fit_text&eval_text:raise ValueError('Fit/report overlap')
    if len({r['id'] for r in rows})!=len(rows):raise ValueError('Duplicate evaluation IDs')
    return rows


def compare(old,new):
    if [r['id'] for r in old]!=[r['id'] for r in new]:raise ValueError('Unpaired results')
    return dict(recovered=sum(not a['choice_correct'] and b['choice_correct'] for a,b in zip(old,new)),regressed=sum(a['choice_correct'] and not b['choice_correct'] for a,b in zip(old,new)),new_wrong_choices=sum(not a['wrong_choice'] and b['wrong_choice'] for a,b in zip(old,new)),correct_resolution_gain=sum(b['correct_resolution']-a['correct_resolution'] for a,b in zip(old,new)))


def vote_metrics(rows,observations):
    counts=collections.Counter()
    for r,o in zip(rows,observations):
        for index,c in enumerate(r['contrasts']):
            for vote in o['outcome']['votes'][c['proposition']]:
                prior=vote['lexical'];state=vote['state'];scores=vote['scores'];ident=vote['evidence_id'];prefix='a' if index==0 else 'b'
                if prior!='unknown' and state!=prior:raise ValueError('Decisive baseline vote changed')
                counts['votes']+=1
                if scores is None:continue
                counts['scored']+=1
                # Authored record IDs are labels only in this evaluator.
                expected='unknown'
                if ident in (prefix+'_yes','text_'+prefix+'_yes'):expected='true'
                elif ident in (prefix+'_no','text_'+prefix+'_no'):expected='false'
                counts['learned_decisive']+=state!='unknown';counts['learned_correct_decisive']+=state!='unknown' and state==expected;counts['learned_wrong_decisive']+=state!='unknown' and state!=expected;counts['unresolved_match']+=vote['unresolved_match']
                counts['expected_'+expected]+=1
    return dict(counts)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('probe','base','control','output'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();fit=training();rows=cases();source=source_snapshot();hashes={k:sha(getattr(a,k).read_bytes()) for k in ('probe','base','control')};control=json.loads(a.control.read_bytes())
    if control['input_sha256']['base']!=hashes['base'] or control['formal_qualification']:raise ValueError('Invalid control')
    train_raw=compact([{k:v for k,v in x.items() if k!='family'} for x in fit]).encode()
    with tempfile.TemporaryDirectory(prefix='alr-c57-') as tmp:
        tr=Path(tmp)/'fit.json';batch=Path(tmp)/'batch.json';tr.write_bytes(train_raw)
        def run(inventory_rows):
            batch.write_bytes(compact([{k:r[k] for k in ('id','request','contrasts')} for r in inventory_rows]).encode())
            result=json.loads(subprocess.check_output([str(a.probe.resolve()),str(tr),str(batch),str(a.base.resolve())],timeout=300))
            if result['training_sha256']!=sha(train_raw) or result['request_sha256']!=sha(batch.read_bytes()) or result['candidate_sha256']!=hashes['base'] or result['source_snapshot']!=source or not result['research_only'] or result['formal_qualification'] or result['action_authorized'] or set(result['outcomes'])!={r['id'] for r in inventory_rows}:raise ValueError('Probe binding mismatch')
            return result
        output=run(rows);rev=run([{**r,'request':{**r['request'],'evidence':list(reversed(r['request']['evidence']))},'contrasts':list(reversed(r['contrasts']))} for r in rows])
        if output['outcomes']!=rev['outcomes']:raise ValueError('Order invariance failed')
    old=[assess(r,output['outcomes'][r['id']]['baseline'],'contrast_lexical') for r in rows];new=[assess(r,output['outcomes'][r['id']]['proposed'],'contrast_learned') for r in rows]
    previous={r['id']:r['outcome'] for r in control['outputs']['contrast_lexical']['observations']}
    if any(r['outcome']!=previous[r['id']] for r in old if r['partition']!='report'):raise ValueError('C56 control drift')
    summaries={};paired={};votes={}
    for partition in ('control','fresh','report'):
        b=[r for r in old if r['partition']==partition];n=[r for r in new if r['partition']==partition];rr=[r for r in rows if r['partition']==partition]
        summaries[partition]={'baseline':summarize(b),'proposed':summarize(n),'by_kind':{k:{'baseline':summarize([r for r in b if r['kind']==k]),'proposed':summarize([r for r in n if r['kind']==k])} for k in sorted({r['kind'] for r in rr})}}
        paired[partition]=compare(b,n);votes[partition]=vote_metrics(rr,n)
        print(partition,{k:{i:v for i,v in summaries[partition][k].items() if i!='transitions'} for k in ('baseline','proposed')},paired[partition],votes[partition],flush=True)
    if source_snapshot()!=source or any(sha(getattr(a,k).read_bytes())!=v for k,v in hashes.items()):raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,input_sha256=hashes,training_sha256=sha(train_raw),training_inventory_sha256=fingerprint(fit),training_examples=fit,inventory_sha256=fingerprint(rows),max_symmetry_error=output['max_symmetry_error'],order_invariant=True,legacy_control_equal=True,summary=summaries,paired=paired,vote_metrics=votes,observations={'baseline':old,'proposed':new},limitations=['Synthetic authored pair labels and family-disjoint report, not independent human review.','Fixed experimental margins and separate balanced logistic heads over frozen features. No threshold search or registered labels.','Unknown polarity on a matched record vetoes the shadow choice; matching can still be wrong. No typed-authority or serving change.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')


if __name__=='__main__':main()
