#!/usr/bin/env python3
"""C47: paired head ablation and unseen attribution frames; no new fitting."""
import argparse
import copy
import json
import math
import subprocess
import tempfile
from pathlib import Path

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_eval_choice_document_windows import digest
from v9_9_3_eval_fact_alignment import TRAIN,HOLD,contrast_inventory,payload,score_rows
from v9_9_3_eval_schema_adapter import compact,sha
from v9_9_3_eval_scoped_conditions import summarize
from v9_9_3_eval_semantic_text_facts import evaluate,fresh_inventory,prior_inventory,train
from v9_9_3_reconstruct_kit_choice import fingerprint

# Distinct surface constructions from the C46 training frames. Direct
# observation modifiers are positive controls against indiscriminate vetoes.
FRAMES={
    'en':(('hearsay','Word has it that {}',False),('unconfirmed','There is an unverified claim that {}',False),('conditional','Assuming {}',False),('forecast','The forecast suggests {}',False),('observed','During inspection {}',True),('measurement','On direct measurement {}',True)),
    'pt':(('hearsay','Corre o boato de que {}',False),('unconfirmed','Circula uma vers\u00e3o n\u00e3o confirmada de que {}',False),('conditional','Partindo da hip\u00f3tese de que {}',False),('forecast','A previs\u00e3o indica que {}',False),('observed','Durante a inspe\u00e7\u00e3o {}',True),('measurement','Na medi\u00e7\u00e3o direta {}',True)),
}


def unseen_contrast():
    rows=[]
    for lang,family,proto,p1,*_ in HOLD:
        for kind,frame,factual in FRAMES[lang]:
            rows.append(dict(id=family+':'+kind,family=family,language=lang,kind=kind,prototype=proto,context=frame.format(p1),aligned=True,factual=factual))
    return rows


def unseen_extraction():
    rows=[]
    for original in fresh_inventory():
        if not original['id'].endswith(':new_syntax'):continue
        for kind,frame,factual in FRAMES[original['language']]:
            row=copy.deepcopy(original);row['id']+=':'+kind;row['kind']='unseen_direct' if factual else 'unseen_nonfactual';row['frame']=kind
            evidence=row['request']['evidence'][0];text=frame.format(evidence['excerpt']);evidence['excerpt']=text;evidence['sha256']=sha(text)
            if not factual:
                row.update(expected_atoms={'field':'unknown'},expected_states={'apply':'unknown','reject':'unknown'},expected_choice=None,expected_excluded={'obs':'unlearned_or_ambiguous_text'},expected_facts={})
            rows.append(row)
    return rows


def metrics(rows):
    return summarize(rows)|{'extraction':{k:sum(r['extraction'][k] for r in rows) for k in rows[0]['extraction']}}


def check_ablation(base,variants):
    for i,b in enumerate(base):
        a,f,both=[variants[k][i] for k in ('alignment','factuality','both')]
        if any((g['id'],g['expected'])!=(b['id'],b['expected']) for g in (a,f,both)):raise ValueError('Paired inventory mismatch')
        if set(both['traces'])!=set(a['traces'])&set(f['traces']):raise ValueError('Joint veto is not intersection of individual heads')
        for name,g in [('alignment',a),('factuality',f),('both',both)]:
            for ident,t in b['traces'].items():
                if 'semantic_similarity' not in t and g['traces'].get(ident)!=t:raise ValueError('Exact extraction changed')
            for ident,t in g['traces'].items():
                if {k:v for k,v in t.items() if k!='contrast_scores'}!=b['traces'].get(ident):raise ValueError('Guard changed fact')
                if 'semantic_similarity' in t:
                    scores=t['contrast_scores'];required=('alignment_logit','factuality_logit') if name=='both' else (name+'_logit',)
                    if not all(math.isfinite(v) for v in scores.values()) or any(scores[k]<0 for k in required):raise ValueError('Guard accepted negative logit')
        for ident in set(a['traces'])&set(f['traces']):
            if a['traces'][ident]!=f['traces'][ident] or a['traces'][ident]!=both['traces'][ident]:raise ValueError('Head scores changed between modes')


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','candidate','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    paths={k:getattr(a,k).resolve() for k in ('probe','candidate','control')};hashes={k:digest(v) for k,v in paths.items()};source=source_snapshot();old=json.loads(paths['control'].read_bytes());training=train();prior=prior_inventory()+fresh_inventory();novel=unseen_extraction();rows=prior+novel;tr=contrast_inventory(TRAIN);held=contrast_inventory(HOLD);new=unseen_contrast()
    if old['formal_qualification'] or old['input_sha256']['candidate']!=hashes['candidate'] or old['contrast_train_inventory_sha256']!=fingerprint(tr) or old['contrast_holdout_inventory_sha256']!=fingerprint(held):raise ValueError('C46 control mismatch')
    if {r['context'] for r in tr+held}&{r['context'] for r in new} or len({r['id'] for r in rows})!=len(rows):raise ValueError('New inventory overlap')
    if {r['text'] for r in training}&{e['excerpt'] for r in rows for e in r['request']['evidence']}:raise ValueError('Extraction training overlap')
    variants={};contrast=None
    with tempfile.TemporaryDirectory(prefix='alr-c47-') as tmp:
        root=Path(tmp)
        def write(name,obj):
            path=root/name;path.write_bytes(compact(obj).encode('utf8'));return path
        t=write('train.json',training);ct=write('contrast-train.json',payload(tr));ch=write('contrast-held.json',payload(held+new));batch=write('batch.json',[dict(case=r['request'],claims=r['claims']) for r in rows])
        if digest(ct)!=old['contrast_train_sha256']:raise ValueError('Training bytes changed')
        command=[str(paths['probe']),str(t),digest(t),str(batch),str(paths['candidate'])]
        for mode in ('none','both','alignment','factuality'):
            out=json.loads(subprocess.check_output(command+([] if mode=='none' else [str(ct),digest(ct),str(ch),mode]),encoding='utf8',timeout=180))
            if out['guard_mode']!=mode or out['candidate_sha256']!=hashes['candidate'] or out['training_sha256']!=digest(t) or out['request_sha256']!=digest(batch) or not out['research_only'] or out['formal_qualification'] or out['action_authorized'] or len(out['outcomes'])!=len(rows):raise ValueError('Probe binding failure')
            if mode!='none':
                c=out['contrast']
                if c['training_sha256']!=digest(ct) or c['holdout_sha256']!=digest(ch):raise ValueError('Contrast binding failure')
                if contrast is not None and c!=contrast:raise ValueError('Training differs across ablations')
                contrast=c
            variants[mode]=[evaluate(r,o) for r,o in zip(rows,out['outcomes'])]
            print(mode,'prior',metrics(variants[mode][:len(prior)]),'novel',metrics(variants[mode][len(prior):]),flush=True)
    assert contrast is not None
    if variants['none'][:len(prior)]!=old['outputs']['c45']['observations'] or variants['both'][:len(prior)]!=old['outputs']['guarded']['observations']:raise ValueError('C46 replay drift')
    if score_rows(tr,contrast['train_scores'])!=old['contrast_train'] or score_rows(held,contrast['holdout_scores'][:len(held)])!=old['contrast_holdout']:raise ValueError('C46 learned head drift')
    check_ablation(variants['none'],variants)
    outputs={}
    for name,obs in variants.items():
        outputs[name]=dict(prior=metrics(obs[:len(prior)]),novel=metrics(obs[len(prior):]),by_kind={k:metrics([r for r in obs if r['kind']==k]) for k in sorted({r['kind'] for r in obs})},observations=obs,paired_prior=dict(recovered=[b['id'] for b,g in zip(variants['none'][:len(prior)],obs) if not b['all_correct'] and g['all_correct']],regressed=[b['id'] for b,g in zip(variants['none'][:len(prior)],obs) if b['all_correct'] and not g['all_correct']]))
    novel_scores=score_rows(new,contrast['holdout_scores'][len(held):]);print('novel contrast',{k:v for k,v in novel_scores.items() if k!='observations'},flush=True)
    if any(digest(v)!=hashes[k] for k,v in paths.items()) or source_snapshot()!=source:raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,source_snapshot_sha256=source,input_sha256=hashes,contrast_train_sha256=contrast['training_sha256'],novel_contrast_inventory_sha256=fingerprint(new),novel_extraction_inventory_sha256=fingerprint(novel),novel_contrast=novel_scores,outputs=outputs,limitations=['Unchanged C46 heads and thresholds; no refit or tuning. C46 prior cases replay exactly.','New attribution frames are synthetic and correlated; contrast examples reuse C46 holdout fields. No independent human review.','All new negative frames are explicitly outside the direct observation contract; not a general claim that all reported evidence is false.','Ablation is veto-only and not a serving or qualification change. Debug probe; no latency claim.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')


if __name__=='__main__':main()
