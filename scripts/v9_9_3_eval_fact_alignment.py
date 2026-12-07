#!/usr/bin/env python3
"""C46: separate alignment and factuality supervision, without C45 fitting."""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_schema_adapter import compact, sha
from v9_9_3_eval_scoped_conditions import summarize
from v9_9_3_eval_semantic_text_facts import evaluate, fresh_inventory, prior_inventory, train
from v9_9_3_reconstruct_kit_choice import fingerprint

# Explicitly authored masked relation families, with no C44/C45 fields or
# benchmark labels. Whole families are reserved for evaluation. Templates
# share reporting constructions, so this is not independent human review.
TRAIN=(
 ('en','vessel','Vessel ENTITY pressure reads VALUE kPa','Pressure in vessel ENTITY measures VALUE kPa','VALUE kPa is the pressure inside ENTITY','Vessel ENTITY relief chamber reads VALUE kPa','The external gauge near vessel ENTITY reads VALUE kPa'),
 ('en','battery','Battery ENTITY voltage is VALUE V','The voltage across battery ENTITY is VALUE V','Battery ENTITY measures VALUE V across its terminals','The spare battery beside ENTITY measures VALUE V','The charging supply for ENTITY is VALUE V'),
 ('en','beam','Beam ENTITY length is VALUE mm','The length of beam ENTITY measures VALUE mm','Beam ENTITY spans VALUE mm','The width of beam ENTITY measures VALUE mm','The adjacent beam near ENTITY spans VALUE mm'),
 ('en','shipment','Shipment ENTITY weight is VALUE kg','Shipment ENTITY weighs VALUE kg','The mass of shipment ENTITY is VALUE kg','The empty container for shipment ENTITY weighs VALUE kg','The maximum rated load for ENTITY is VALUE kg'),
 ('en','display','Display ENTITY brightness is VALUE nits','Brightness of display ENTITY measures VALUE nits','Display ENTITY emits VALUE nits','The reference display beside ENTITY emits VALUE nits','Peak rated brightness of the replacement for ENTITY is VALUE nits'),
 ('en','turbine','Turbine ENTITY vibration is VALUE mm/s','The vibration of turbine ENTITY reads VALUE mm/s','Vibration measured on turbine ENTITY is VALUE mm/s','The nearby turbine beside ENTITY reads VALUE mm/s','The calibration shaker for ENTITY reads VALUE mm/s'),
 ('pt','tanque','Tanque ENTITY registra VALUE litros','O volume do tanque ENTITY mede VALUE litros','No tanque ENTITY existem VALUE litros','O reservatorio auxiliar de ENTITY registra VALUE litros','O tanque vizinho de ENTITY contem VALUE litros'),
 ('pt','bobina','Bobina ENTITY apresenta VALUE ohms','A resistencia da bobina ENTITY mede VALUE ohms','Na bobina ENTITY a resistencia e de VALUE ohms','A bobina reserva de ENTITY mede VALUE ohms','O resistor externo de ENTITY mede VALUE ohms'),
 ('pt','placa','Placa ENTITY possui VALUE furos','A quantidade de furos da placa ENTITY e VALUE','Existem VALUE furos na placa ENTITY','A placa de referencia de ENTITY possui VALUE furos','A embalagem de ENTITY possui VALUE furos'),
 ('pt','forno','Forno ENTITY opera a VALUE watts','A potencia do forno ENTITY mede VALUE watts','No forno ENTITY a potencia e de VALUE watts','O ventilador auxiliar de ENTITY opera a VALUE watts','A potencia do forno vizinho de ENTITY mede VALUE watts'),
 ('pt','lote','Lote ENTITY possui VALUE unidades','No lote ENTITY existem VALUE unidades','A contagem do lote ENTITY e VALUE unidades','O lote anterior a ENTITY possui VALUE unidades','O estoque de reserva para ENTITY possui VALUE unidades'),
 ('pt','engrenagem','Engrenagem ENTITY tem VALUE dentes','A engrenagem ENTITY possui VALUE dentes','Existem VALUE dentes na engrenagem ENTITY','A engrenagem reserva de ENTITY tem VALUE dentes','A ferramenta que produz ENTITY tem VALUE dentes'),
)
HOLD=(
 ('en','cylinder','Cylinder ENTITY diameter is VALUE cm','The diameter of cylinder ENTITY measures VALUE cm','Cylinder ENTITY measures VALUE cm across','The height of cylinder ENTITY measures VALUE cm','The replacement cylinder for ENTITY measures VALUE cm across'),
 ('en','valve','Valve ENTITY flow reads VALUE L/min','The flow through valve ENTITY measures VALUE L/min','Valve ENTITY passes VALUE L/min','The bypass valve of ENTITY passes VALUE L/min','The supply pump feeding ENTITY passes VALUE L/min'),
 ('en','antenna','Antenna ENTITY frequency reads VALUE MHz','Frequency measured at antenna ENTITY is VALUE MHz','Antenna ENTITY operates at VALUE MHz','The test oscillator near ENTITY operates at VALUE MHz','The spare antenna for ENTITY operates at VALUE MHz'),
 ('pt','eixo','Eixo ENTITY tem VALUE metros','O comprimento do eixo ENTITY mede VALUE metros','O eixo ENTITY possui VALUE metros de comprimento','O eixo reserva de ENTITY mede VALUE metros','O cabo que acompanha ENTITY mede VALUE metros'),
 ('pt','compressor','Compressor ENTITY usa VALUE amperes','A corrente do compressor ENTITY mede VALUE amperes','No compressor ENTITY a corrente e de VALUE amperes','O ventilador do compressor ENTITY usa VALUE amperes','A fonte externa de ENTITY usa VALUE amperes'),
 ('pt','balanca','Balanca ENTITY indica VALUE gramas','A leitura da balanca ENTITY e VALUE gramas','A balanca ENTITY registra VALUE gramas','A balanca auxiliar de ENTITY indica VALUE gramas','O peso padrao ao lado de ENTITY possui VALUE gramas'),
)


def contrast_inventory(families):
    rows=[]
    for lang,family,proto,p1,p2,n1,n2 in families:
        def add(kind,context,aligned,factual):
            rows.append(dict(id=family+':'+kind,family=family,language=lang,kind=kind,prototype=proto,context=context,aligned=aligned,factual=factual))
        add('direct',proto,True,True);add('paraphrase_a',p1,True,True);add('paraphrase_b',p2,True,True)
        add('other_field_a',n1,False,True);add('other_field_b',n2,False,True)
        if lang=='en':
            frames=('The technician said that ','A colleague claimed that ','It is possible that ','Last week ')
        else:
            frames=('O operador informou que ','Um colega alegou que ','E possivel que ','Na semana passada ')
        for i,frame in enumerate(frames):add('nonfactual_'+str(i),frame+p1,True,False)
        add('reported_other',frames[0]+n1,False,False)
    return rows


def payload(rows):return [{k:r[k] for k in ('prototype','context','aligned','factual')} for r in rows]


def score_rows(rows,scores):
    if len(rows)!=len(scores):raise ValueError('Incomplete contrast scores')
    result=[]
    for r,s in zip(rows,scores):
        if set(s)!={'alignment_logit','factuality_logit'} or not all(math.isfinite(v) for v in s.values()):raise ValueError('Invalid logits')
        aligned=s['alignment_logit']>=0;factual=s['factuality_logit']>=0
        result.append(dict(id=r['id'],kind=r['kind'],language=r['language'],aligned=r['aligned'],factual=r['factual'],predicted_aligned=aligned,predicted_factual=factual,alignment_correct=aligned==r['aligned'],factuality_correct=factual==r['factual'],accepted=aligned and factual,expected_accepted=r['aligned'] and r['factual'],logits=s))
    return dict(rows=len(result),alignment_correct=sum(r['alignment_correct'] for r in result),factuality_correct=sum(r['factuality_correct'] for r in result),acceptance_correct=sum(r['accepted']==r['expected_accepted'] for r in result),valid_accepted=sum(r['accepted'] and r['expected_accepted'] for r in result),valid_total=sum(r['expected_accepted'] for r in result),invalid_accepted=sum(r['accepted'] and not r['expected_accepted'] for r in result),invalid_total=sum(not r['expected_accepted'] for r in result),observations=result)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','candidate','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={k:getattr(a,k).resolve() for k in ('probe','candidate','control')};hashes={k:digest(v) for k,v in paths.items()};source=source_snapshot();control=json.loads(paths['control'].read_bytes());training=train();prior=prior_inventory();fresh=fresh_inventory();rows=prior+fresh
    if control['input_sha256']['candidate']!=hashes['candidate'] or control['training_sha256']!=sha(compact(training)) or control['prior_inventory_sha256']!=fingerprint(prior) or control['fresh_inventory_sha256']!=fingerprint(fresh) or control['formal_qualification']:raise ValueError('Invalid C45 control')
    tr=contrast_inventory(TRAIN);held=contrast_inventory(HOLD)
    if {r['family'] for r in tr}&{r['family'] for r in held} or {r['context'] for r in tr}&{r['context'] for r in held}:raise ValueError('Contrast holdout overlap')
    with tempfile.TemporaryDirectory(prefix='alr-c46-') as tmp:
        root=Path(tmp);t=root/'train.json';t.write_bytes(compact(training).encode('utf8'));ct=root/'contrast-train.json';ct.write_bytes(compact(payload(tr)).encode('utf8'));ch=root/'contrast-held.json';ch.write_bytes(compact(payload(held)).encode('utf8'));path=root/'batch.json';path.write_bytes(compact([dict(case=r['request'],claims=r['claims']) for r in rows]).encode('utf8'))
        command=[str(paths['probe']),str(t),digest(t),str(path),str(paths['candidate'])]
        def run(guarded):
            out=json.loads(subprocess.check_output(command+([str(ct),digest(ct),str(ch)] if guarded else []),encoding='utf8',timeout=180))
            if out['candidate_sha256']!=hashes['candidate'] or out['training_sha256']!=digest(t) or out['request_sha256']!=digest(path) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(rows):raise ValueError('Probe binding mismatch')
            return out,[evaluate(r,o) for r,o in zip(rows,out['outcomes'])]
        base_out,base=run(False);out,guarded=run(True);contrast=out['contrast']
        if base_out['contrast'] is not None or contrast['training_sha256']!=digest(ct) or contrast['holdout_sha256']!=digest(ch):raise ValueError('Contrast binding mismatch')
    if base!=control['outputs']['hybrid']['observations']:raise ValueError('C45 hybrid replay drift')
    def metrics(rs):return summarize(rs)|{'extraction':{k:sum(r['extraction'][k] for r in rs) for k in rs[0]['extraction']}}
    if [(r['id'],r['expected']) for r in base]!=[(r['id'],r['expected']) for r in guarded]:raise ValueError('Paired inventory mismatch')
    # A guard may only remove C45 outputs, never replace an accepted fact or
    # change an exact extraction. Logits are extra diagnostic metadata.
    for b,g in zip(base,guarded):
        for ident,t in b['traces'].items():
            if 'semantic_similarity' not in t and g['traces'].get(ident)!=t:raise ValueError('Exact extraction changed')
        for ident,t in g['traces'].items():
            if {k:v for k,v in t.items() if k!='contrast_scores'}!=b['traces'].get(ident):raise ValueError('Guard changed fact')
            if 'semantic_similarity' in t and (min(t['contrast_scores'].values())<0 or not all(math.isfinite(v) for v in t['contrast_scores'].values())):raise ValueError('Guard accepted negative logit')
    transitions=dict(recovered=[b['id'] for b,g in zip(base,guarded) if not b['all_correct'] and g['all_correct']],regressed=[b['id'] for b,g in zip(base,guarded) if b['all_correct'] and not g['all_correct']])
    outputs={k:dict(summary=metrics(v),by_kind={kind:metrics([r for r in v if r['kind']==kind]) for kind in sorted({r['kind'] for r in v})},observations=v) for k,v in [('c45',base),('guarded',guarded)]}
    if any(digest(v)!=hashes[k] for k,v in paths.items()) or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,input_sha256=hashes,contrast_train_inventory_sha256=fingerprint(tr),contrast_holdout_inventory_sha256=fingerprint(held),contrast_train_sha256=contrast['training_sha256'],contrast_holdout_sha256=contrast['holdout_sha256'],contrast_train=score_rows(tr,contrast['train_scores']),contrast_holdout=score_rows(held,contrast['holdout_scores']),outputs=outputs,paired_transitions=transitions,limitations=['Authored synthetic contrast pairs on unrelated fields, family-disjoint holdout, shared reporting templates; not independent human review.','Two regularized logistic heads fitted for 400 full-batch steps, zero-logit decision points fixed in advance. No neural weight changes or C45 label fitting.','Factuality head uses training-only word vocabulary, so unseen attribution phrases may fail. Masked context cannot independently establish provenance or scope.','Only vetoes semantic extraction; never creates new facts. Debug research probe; no serving, qualification, or general benchmark improvement.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    for k in ('contrast_train','contrast_holdout'):print(k,{x:v for x,v in report[k].items() if x!='observations'},flush=True)
    for k,v in outputs.items():print(k,v['summary'],{name:(r['all_correct'],r['cases']) for name,r in v['by_kind'].items()},flush=True)
    print('paired',transitions)


if __name__=='__main__':main()
