#!/usr/bin/env python3
"""C48: learned seven-state information presentation; no prior labels fitted."""
import argparse
import collections
import json
import math
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_schema_adapter import compact,sha
from v9_9_3_eval_fact_ablation import metrics,unseen_extraction
from v9_9_3_eval_semantic_text_facts import evaluate,prior_inventory,fresh_inventory,train
from v9_9_3_reconstruct_kit_choice import fingerprint

STATES=('observed','reported','hypothetical','conditional','forecast','historical','unconfirmed')
# Authored disjoint domains and construction sets. These labels describe
# the presentation of a proposition, not independently established truth.
TRAIN_DOMAINS={
 'en':('Pump ENTITY delivers VALUE liters','Meter ENTITY records VALUE pulses','Panel ENTITY draws VALUE watts','Tank ENTITY holds VALUE gallons'),
 'pt':('Bomba ENTITY fornece VALUE litros','Medidor ENTITY registra VALUE pulsos','Painel ENTITY consome VALUE watts','Tanque ENTITY comporta VALUE galões'),
}
HOLD_DOMAINS={
 'en':('Kiln ENTITY consumes VALUE joules','Rotor ENTITY turns at VALUE rpm'),
 'pt':('Forno ENTITY consome VALUE joules','Rotor ENTITY gira a VALUE rpm'),
}
TRAIN_FRAMES={
 'en':( ('{}','A current reading shows {}','The instrument directly records {}'),('The witness states that {}','An operator recounts that {}','According to a colleague {}'),('Imagine that {}','Consider a hypothetical case where {}','Suppose for illustration that {}'),('Provided that {}','If it turns out that {}','This rule applies whenever {}'),('Tomorrow the model projects that {}','The estimated future reading is that {}','The simulation predicts that {}'),('In the previous inspection {}','The old log shows that {}','At the earlier checkpoint {}'),('It remains unclear whether {}','No verification yet establishes whether {}','The alleged reading is that {}')),
 'pt':( ('{}','A leitura atual mostra que {}','O instrumento registra diretamente que {}'),('A testemunha declara que {}','Um operador relata que {}','Segundo um colega {}'),('Imagine que {}','Considere um cenário fictício no qual {}','Suponha para ilustração que {}'),('Desde que {}','Caso se constate que {}','Esta regra vale sempre que {}'),('Para amanhã o modelo projeta que {}','A estimativa futura indica que {}','A simulação prevê que {}'),('Na inspeção anterior {}','O registro antigo mostra que {}','No ponto de controle anterior {}'),('Ainda não se sabe se {}','Nenhuma verificação estabelece se {}','A suposta leitura é que {}')),
}
HOLD_FRAMES={
 'en':( ('The latest measured result is that {}','A direct sensor reading confirms {}'),('A contractor recounted that {}','By the supervisor’s account {}'),('As a thought experiment {}','In an imaginary scenario {}'),('On the proviso that {}','Subject to the requirement that {}'),('The expected outcome next month is that {}','A future projection puts it this way {}'),('At the last recorded service {}','In the archived measurement {}'),('The assertion awaits corroboration that {}','Whether {} remains undetermined')),
 'pt':( ('O resultado medido agora é que {}','Uma leitura direta confirma que {}'),('O prestador contou que {}','Conforme a versão do supervisor {}'),('Como exercício de imaginação {}','Num cenário imaginário {}'),('Sob a exigência de que {}','Na eventualidade de que {}'),('O resultado esperado no próximo mês é que {}','Uma projeção futura aponta que {}'),('Na última manutenção registrada {}','Na medição arquivada {}'),('Falta comprovar a afirmação de que {}','Permanece indeterminado se {}')),
}


def inventory(domains,frames):
    rows=[]
    for lang,items in domains.items():
        for i,body in enumerate(items):
            for state,variants in zip(STATES,frames[lang]):
                for j,frame in enumerate(variants):
                    rows.append(dict(id=f'{lang}:{i}:{state}:{j}',language=lang,state=state,context=frame.format(body),frame=frame))
    return rows


def payload(rows):return [{k:r[k] for k in ('context','state')} for r in rows]


def assess_states(rows,predictions):
    if len(rows)!=len(predictions):raise ValueError('Incomplete state inventory')
    observations=[]
    for r,p in zip(rows,predictions):
        scores=p['scores'];state=p['state'];margin=p['margin']
        if len(scores)!=7 or not all(math.isfinite(s) for s in scores) or not math.isfinite(margin):raise ValueError('Invalid state scores')
        ranked=sorted(range(7),key=lambda i:-scores[i]);expected_margin=scores[ranked[0]]-scores[ranked[1]]
        if abs(margin-expected_margin)>1e-12 or state!=(STATES[ranked[0]] if margin>=.05 else None):raise ValueError('Invalid state decision')
        observations.append(dict(id=r['id'],language=r['language'],gold=r['state'],predicted=state,correct=state==r['state'],prediction=p))
    return dict(rows=len(rows),correct=sum(r['correct'] for r in observations),abstained=sum(r['predicted'] is None for r in observations),valid_observed=sum(r['gold']=='observed' and r['predicted']=='observed' for r in observations),observed_total=sum(r['gold']=='observed' for r in observations),false_observed=sum(r['gold']!='observed' and r['predicted']=='observed' for r in observations),by_state={s:dict(rows=sum(r['gold']==s for r in observations),correct=sum(r['gold']==s and r['correct'] for r in observations)) for s in STATES},observations=observations)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','candidate','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={k:getattr(a,k).resolve() for k in ('probe','candidate','control')};hashes={k:digest(v) for k,v in paths.items()};source=source_snapshot();old=json.loads(paths['control'].read_bytes());rows=prior_inventory()+fresh_inventory()+unseen_extraction();tr=inventory(TRAIN_DOMAINS,TRAIN_FRAMES);held=inventory(HOLD_DOMAINS,HOLD_FRAMES)
    if old['formal_qualification'] or old['input_sha256']['candidate']!=hashes['candidate']:raise ValueError('C47 control mismatch')
    if {r['context'] for r in tr}&{r['context'] for r in held} or {r['frame'] for r in tr}&{r['frame'] for r in held}:raise ValueError('State construction overlap')
    with tempfile.TemporaryDirectory(prefix='alr-c48-') as tmp:
        root=Path(tmp)
        def write(name,obj):
            path=root/name;path.write_bytes(compact(obj).encode('utf8'));return path
        exact=write('exact.json',train());t=write('train.json',payload(tr));h=write('held.json',payload(held));b=write('batch.json',[dict(case=r['request'],claims=r['claims']) for r in rows]);out=json.loads(subprocess.check_output([str(paths['probe']),str(paths['candidate']),str(exact),str(t),digest(t),str(h),str(b)],encoding='utf8',timeout=180))
        if out['candidate_sha256']!=hashes['candidate'] or any(out[k]!=digest(v) for k,v in [('exact_training_sha256',exact),('state_training_sha256',t),('state_holdout_sha256',h),('request_sha256',b)]) or not out['research_only'] or out['formal_qualification'] or out['action_authorized']:raise ValueError('Probe binding failure')
    baseline=[evaluate(r,o) for r,o in zip(rows,out['baseline'])];guarded=[evaluate(r,o) for r,o in zip(rows,out['guarded'])]
    if len(baseline)!=len(rows) or len(guarded)!=len(rows) or baseline!=old['outputs']['none']['observations']:raise ValueError('C47 baseline replay drift')
    for x,y in zip(baseline,guarded):
        for k,t in x['traces'].items():
            if 'semantic_similarity' not in t and y['traces'].get(k)!=t:raise ValueError('Exact extraction changed')
        if any(x['traces'].get(k)!=v for k,v in y['traces'].items()):raise ValueError('State guard changed fact')
    outputs={}
    for k,rs in [('baseline',baseline),('state_guard',guarded)]:
        outputs[k]=dict(prior=metrics(rs[:312]),novel=metrics(rs[312:]),by_kind={kind:metrics([r for r in rs if r['kind']==kind]) for kind in sorted({r['kind'] for r in rs})},observations=rs)
    transitions=dict(recovered=[x['id'] for x,y in zip(baseline,guarded) if not x['all_correct'] and y['all_correct']],regressed=[x['id'] for x,y in zip(baseline,guarded) if x['all_correct'] and not y['all_correct']])
    if any(digest(v)!=hashes[k] for k,v in paths.items()) or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,input_sha256=hashes,state_training_sha256=out['state_training_sha256'],state_holdout_sha256=out['state_holdout_sha256'],training_inventory_sha256=fingerprint(tr),holdout_inventory_sha256=fingerprint(held),train_states=assess_states(tr,out['train_scores']),holdout_states=assess_states(held,out['holdout_scores']),outputs=outputs,transitions=transitions,limitations=['Authored synthetic labels, not independent review; domain and construction split is explicit but correlated.','Seven class centroids over full and introductory masked context; frozen encoder and fixed margin .05, no threshold search or prior label fitting.','A state label is linguistic presentation, not evidence authenticity. Only observed permits semantic extraction; exact templates bypass the guard.','No production integration, global benchmark, optimized latency or qualification claim.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    for k in ('train_states','holdout_states'):print(k,{x:v for x,v in report[k].items() if x!='observations'},flush=True)
    for k,v in outputs.items():print(k,'prior',v['prior'],'novel',v['novel'],flush=True)
    print('transitions',len(transitions['recovered']),len(transitions['regressed']))


if __name__=='__main__':main()
