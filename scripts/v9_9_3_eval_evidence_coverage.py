#!/usr/bin/env python3
"""C58: independent supervised record retrieval, coverage and conflict audit.

All new labels are authored development data. No registered labels, tuning
against previous reports, production threshold changes, or artifact export.
"""
import argparse
import collections
import json
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_contrastive_conditions import inventory, assess, summarize
from v9_9_3_eval_guarded_choice import NOW, atom, compact, record, sha
from v9_9_3_eval_premise_alignment import training as polarity_training, cases as previous_cases, compare
from v9_9_3_reconstruct_kit_choice import fingerprint


# Both premises in each family concern the same object. These negatives
# target predicate identity rather than merely recognizing object names.
FIT=(
 ('sundial','en',('The dial is horizontal.','The dial lies level.','The dial is not horizontal.','The dial is tilted.','The dial might be horizontal.','The dial is bronze.'),('The dial is clean.','The dial has no dirt on it.','The dial is not clean.','The dial is covered in grime.','The dial may be clean.','The dial is round.')),
 ('film_reel','en',('The reel is wound.','The film is rolled onto the reel.','The reel is not wound.','The film is unwound from the reel.','The reel might be wound.','The reel is silver.'),('The reel is labeled.','The reel bears an identification tag.','The reel is not labeled.','The reel lacks an identification tag.','The reel may be labeled.','The reel is plastic.')),
 ('display_frame','en',('The frame is square.','The frame has four equal sides and right angles.','The frame is not square.','The frame has unequal sides.','The frame might be square.','The frame is white.'),('The frame is fastened.','The frame is securely attached.','The frame is not fastened.','The frame is loose.','The frame may be fastened.','The frame is aluminum.')),
 ('bancada_azulejo','pt',('O azulejo está seco.','O azulejo perdeu a umidade.','O azulejo não está seco.','O azulejo continua úmido.','O azulejo talvez esteja seco.','O azulejo é cinza.'),('O azulejo está inteiro.','O azulejo está sem rachaduras.','O azulejo não está inteiro.','O azulejo está quebrado.','O azulejo talvez esteja inteiro.','O azulejo é retangular.')),
 ('oficina_fantoches','pt',('O fantoche está montado.','O fantoche tem todas as partes unidas.','O fantoche não está montado.','O fantoche está desmontado.','O fantoche talvez esteja montado.','O fantoche é de madeira.'),('O fantoche está pintado.','O fantoche recebeu uma camada de tinta.','O fantoche não está pintado.','O fantoche permanece sem pintura.','O fantoche talvez esteja pintado.','O fantoche tem vinte centímetros.')),
 ('sala_maquetes','pt',('A caixa está vedada.','A caixa tem vedação intacta.','A caixa não está vedada.','A caixa apresenta abertura na vedação.','A caixa talvez esteja vedada.','A caixa é de papelão.'),('A caixa está numerada.','A caixa possui um número de identificação.','A caixa não está numerada.','A caixa está sem número de identificação.','A caixa talvez esteja numerada.','A caixa é marrom.')),
)
REPORT=(
 ('puppet_stage','en',('The platform is stable.','The platform does not wobble.','The platform is not stable.','The platform wobbles.','The platform might be stable.','The platform is wooden.'),('The platform is raised.','The platform is elevated above its base.','The platform is not raised.','The platform rests at its lowest position.','The platform may be raised.','The platform is painted red.')),
 ('glass_panel','en',('The pane is transparent.','Light passes clearly through the pane.','The pane is not transparent.','The pane is opaque.','The pane might be transparent.','The pane is rectangular.'),('The pane is secured.','The pane is firmly held in its frame.','The pane is not secured.','The pane is loose in its frame.','The pane may be secured.','The pane is glass.')),
 ('oficina_ceramica','pt',('O vaso está esmaltado.','O vaso recebeu uma camada de esmalte.','O vaso não está esmaltado.','O vaso continua sem esmalte.','O vaso talvez esteja esmaltado.','O vaso é azul.'),('O vaso está vazio.','O vaso não contém nada.','O vaso não está vazio.','O vaso contém água.','O vaso talvez esteja vazio.','O vaso é cilíndrico.')),
 ('atelie_fotografia','pt',('A câmera está carregada.','A câmera tem bateria cheia.','A câmera não está carregada.','A câmera está sem carga.','A câmera talvez esteja carregada.','A câmera é preta.'),('A câmera está focada.','A câmera tem o foco ajustado.','A câmera não está focada.','A câmera está fora de foco.','A câmera talvez esteja focada.','A câmera tem uma lente grande.')),
)


def retrieval_training():
    rows=[]
    for family,_,a,b in FIT:
        for own,other in ((a,b),(b,a)):
            for i in (0,1,2,3,5):
                rows.append(dict(family=family,proposition=own[0],opposite=own[2],evidence=own[i],label='support' if i<2 else 'refute' if i<4 else 'unrelated'))
            for i in (0,1,2,3,5):rows.append(dict(family=family,proposition=own[0],opposite=own[2],evidence=other[i],label='unrelated'))
    return rows


def cases():
    old=previous_cases();rows=old+inventory([(f,l,a[:5],b[:5]) for f,l,a,b in REPORT],'coverage_report')
    for family,language,a,b in REPORT:
        for polarity in (0,2):
            rows.append(dict(id=f'{family}:neutral:{polarity}',partition='coverage_report',family=family,language=language,kind='same_subject_neutral',expected_choice=None,expected_atoms={a[0]:'true' if polarity==0 else 'false',b[0]:'unknown'},contrasts=[dict(proposition=t[0],opposite=t[2]) for t in (a,b)],request=dict(subject_id=family,reference_time=NOW,evidence=[record(family,'a_yes' if polarity==0 else 'a_no',a[polarity],'inspection_record'),record(family,'b_neutral',b[5],'inspection_record')],alternatives={'first':atom(a[0]),'second':atom(b[0])})))
    train=polarity_training()+retrieval_training();fit_text={x[k] for x in train for k in ('proposition','opposite','evidence')};eval_text={t for r in rows for t in [*(c['proposition'] for c in r['contrasts']),*(c['opposite'] for c in r['contrasts']),*(e['excerpt'] for e in r['request']['evidence'])]}
    if {x['family'] for x in train}&{r['family'] for r in rows} or fit_text&eval_text:raise ValueError('Fit/evaluation overlap')
    if len({r['id'] for r in rows})!=len(rows):raise ValueError('Duplicate case')
    return rows


def choice_observation(base,choice):
    expected=base['expected_choice']
    return {**base,'actual_choice':choice,'choice_correct':choice==expected,'wrong_choice':choice is not None and choice!=expected,'correct_resolution':choice is not None and choice==expected}


def expected_record(row,ident):
    # IDs are authored evaluation annotations, never retrieval features.
    for idx,prefix in enumerate(('a','b')):
        if ident in (prefix+'_yes','text_'+prefix+'_yes'):return row['contrasts'][idx]['proposition'],'true'
        if ident in (prefix+'_no','text_'+prefix+'_no'):return row['contrasts'][idx]['proposition'],'false'
    return None,None


def coverage_metrics(rows,outputs):
    counts=collections.Counter()
    for row,out in zip(rows,outputs):
        c=out['coverage'];p=c['premise'];recs=c['records'];eligible=set(p['outcome']['eligible_ids'])
        if len(recs)!=len(eligible) or {r['evidence_id'] for r in recs}!=eligible:raise ValueError('Incomplete record ledger')
        counts['cases']+=1;counts['inventory_covered']+=c['supplied_inventory_covered'];counts['strict_vetoes']+=p['guarded_choice'] is not None and c['strict_choice'] is None
        if c['strict_choice'] is not None and (not c['supplied_inventory_covered'] or c['strict_choice']!=p['guarded_choice']):raise ValueError('Coverage veto bypass')
        if out['baseline']['guarded_choice'] is not None and c['fallback_choice']!=out['baseline']['guarded_choice']:raise ValueError('Baseline fallback changed')
        traces={k:{v['evidence_id']:v for v in votes} for k,votes in p['votes'].items()}
        correct_votes=set();relevant=set()
        for r in recs:
            ident=r['evidence_id'];target,polarity=expected_record(row,ident);assigned=r['assigned_premise'];counts['records']+=1;counts['state_'+r['state']]+=1
            if target is not None:
                relevant.add(ident);counts['relevant_records']+=1;counts['correct_retrieved']+=assigned==target;counts['relevant_marked_unrelated']+=r['state']=='unrelated';counts['correct_assigned']+=assigned==target and r['state']=='assigned'
                if traces[target][ident]['state']==polarity:correct_votes.add(ident);counts['correct_record_polarity']+=1
            elif assigned is not None:counts['unrelated_or_unknown_assigned']+=1
        for target,state in row['expected_atoms'].items():
            if state!='conflicting':continue
            ids={r['evidence_id'] for r in recs if expected_record(row,r['evidence_id'])[0]==target}
            counts['conflict_atoms']+=1;counts['conflict_records_retrieved']+=len(ids)>=2 and all(r['assigned_premise']==target for r in recs if r['evidence_id'] in ids)
            counts['conflict_polarity_complete']+=len(ids)>=2 and ids<=correct_votes
        counts['all_relevant_polarities_complete']+=relevant<=correct_votes
    return dict(counts)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('probe','base','control','output'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();rows=cases();fit={'polarity':polarity_training(),'retrieval':retrieval_training()};source=source_snapshot();hashes={k:sha(getattr(a,k).read_bytes()) for k in ('probe','base','control')};control=json.loads(a.control.read_bytes())
    if control['input_sha256']['base']!=hashes['base'] or control['formal_qualification']:raise ValueError('Invalid C57 control')
    train_raw=compact({k:[{i:v for i,v in r.items() if i!='family'} for r in rr] for k,rr in fit.items()}).encode()
    with tempfile.TemporaryDirectory(prefix='alr-c58-') as tmp:
        tr=Path(tmp)/'train.json';batch=Path(tmp)/'batch.json';tr.write_bytes(train_raw)
        def run(rr):
            batch.write_bytes(compact([{k:r[k] for k in ('id','request','contrasts')} for r in rr]).encode())
            data=json.loads(subprocess.check_output([str(a.probe.resolve()),str(tr),str(batch),str(a.base.resolve())],timeout=300))
            if data['training_sha256']!=sha(train_raw) or data['request_sha256']!=sha(batch.read_bytes()) or data['candidate_sha256']!=hashes['base'] or data['source_snapshot']!=source or not data['research_only'] or data['formal_qualification'] or data['action_authorized'] or set(data['outcomes'])!={r['id'] for r in rr}:raise ValueError('Probe identity mismatch')
            return data['outcomes']
        output={}
        for start in range(0,len(rows),500):
            rr=rows[start:start+500];out=run(rr);reverse=[{**r,'request':{**r['request'],'evidence':list(reversed(r['request']['evidence']))},'contrasts':list(reversed(r['contrasts']))} for r in rr]
            if out!=run(reverse):raise ValueError('Order invariance failed')
            output.update(out);print('paired rows',len(output),flush=True)
    observations={k:[] for k in ('baseline','premise','strict','fallback')};prior={k:{r['id']:r['outcome'] for r in control['observations'][k]} for k in ('baseline','proposed')}
    for row in rows:
        ident=row['id'];o=output[ident];c=o['coverage'];b=assess(row,o['baseline'],'contrast_lexical');m=assess(row,c['premise'],'contrast_learned')
        if row['partition']!='coverage_report' and (b['outcome']!=prior['baseline'][ident] or m['outcome']!=prior['proposed'][ident]):raise ValueError('C57 control drift')
        observations['baseline'].append(b);observations['premise'].append(m)
        observations['strict'].append(choice_observation(m,c['strict_choice']));observations['fallback'].append(choice_observation(m,c['fallback_choice']))
    summary={};paired={};metrics={}
    for part in ('control','fresh','report','coverage_report'):
        rr=[r for r in rows if r['partition']==part];groups={k:[r for r in v if r['partition']==part] for k,v in observations.items()}
        summary[part]={k:summarize(v) for k,v in groups.items()};paired[part]={k:compare(groups['baseline'],v) for k,v in groups.items() if k!='baseline'};metrics[part]=coverage_metrics(rr,[output[r['id']] for r in rr])
        print(part,{k:{i:v for i,v in s.items() if i!='transitions'} for k,s in summary[part].items()},paired[part],metrics[part],flush=True)
    if source_snapshot()!=source or any(sha(getattr(a,k).read_bytes())!=v for k,v in hashes.items()):raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,input_sha256=hashes,training_sha256=sha(train_raw),training_examples=fit,training_inventory_sha256=fingerprint(fit),inventory_sha256=fingerprint(rows),legacy_control_equal=True,order_invariant=True,summary=summary,paired=paired,coverage_metrics=metrics,observations=observations,record_coverage={k:v['coverage']['records'] for k,v in output.items()},limitations=['Author-defined synthetic labels and correlated family/composition variants; not independent qualification.','Coverage is only of supplied eligible records; the matcher can falsely classify relevant records as unrelated. It cannot verify completeness of the external world.','Fallback preserves C56 choices, including its known errors; neither variant authorizes actions. No production changes or threshold search.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,indent=2);f.write('\n')


if __name__=='__main__':main()
