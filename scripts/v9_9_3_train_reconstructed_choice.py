#!/usr/bin/env python3
"""C21: train a candidate-conditioned window selector on reconstructed Kit JEV dev examples.

Same architecture and fixed 400-step budget as C20. Supervise ranking with
original question gold and a small observation-attention loss, not invented
per-document truth labels. No regression data is read until weights freeze.
The model remains offline, uncalibrated and ineligible for promotion.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn

from v9_9_3_reconstruct_kit_choice import fingerprint,is_dev,split_for
from v9_9_3_train_choice_window_aggregator import Aggregator,FEATURES,extract
from v9_9_3_eval_choice_document_windows import digest,top_label


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('probe','candidate','corpus','regression-probe','output'):
        p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    torch.manual_seed(104);torch.set_num_threads(2)
    hashes={k:digest(getattr(a,k)) for k in ('probe','candidate','corpus')}
    corpus=json.loads(a.corpus.read_bytes()); train,held=corpus['train'],corpus['holdout']
    for name,rows in [('train',train),('holdout',held)]:
        if fingerprint(rows)!=corpus[name+'_inventory_sha256'] or not all(is_dev(r['family']) and split_for(r['family'])==name and r['split']==name for r in rows):raise ValueError('Invalid development inventory binding')
    if {r['family'] for r in train}&{r['family'] for r in held}:raise ValueError('Overlapping families')
    def capture(items):
        out=[]
        with tempfile.TemporaryDirectory(prefix='alr-c21-choice-') as tmp:
            path=Path(tmp)/'request.json'
            for i,item in enumerate(items):
                path.write_text(json.dumps(item['request'],ensure_ascii=False),encoding='utf8')
                res=json.loads(subprocess.check_output([str(a.probe.resolve()),str(a.candidate.resolve()),str(path)],encoding='utf8',timeout=60))
                if res['candidate_sha256']!=hashes['candidate'] or res['request_sha256']!=digest(path) or not res['result']['research_only'] or res['result']['action_authorized'] or res['result']['formal_qualification']:raise ValueError('Probe binding failed')
                row=res['result']['questions']['routing'];labels=sorted(item['request']['questions']['routing']['criteria'])
                indices=[i for i,d in enumerate(row['documents']) if d['evidence_id']==item['observation_id']]
                if len(indices)!=1:raise ValueError('Question-local observation absent or duplicated: '+item['id'])
                out.append((extract(row,labels),labels.index(item['gold']),row,labels,item['id'],indices[0]))
                if (i+1)%50==0:print('captured',i+1,'of',len(items),flush=True)
        return out
    training,holdout=capture(train),capture(held)
    print('captured train/holdout',len(training),len(holdout),flush=True)
    all_train=torch.cat([x.reshape(-1,len(FEATURES)) for x,*_ in training]);mean=all_train.mean(0);scale=all_train.std(0,unbiased=False).clamp_min(0.05)
    model=Aggregator();optimizer=torch.optim.AdamW(model.parameters(),lr=.003,weight_decay=.02);rng=np.random.default_rng(104)
    for step in range(400):
        losses=[]
        for idx in rng.choice(len(training),size=12,replace=False):
            x,y,_,_,_,observation=training[int(idx)]
            z=model.window((x-mean)/scale); attention=z[...,0].softmax(-1);scores=(attention*(x[...,0]+z[...,1])).sum(-1)
            # The observed item is relevant by construction, but rules and
            # context can also be necessary. Do not label other documents false.
            relevance=-torch.log(attention[y,observation].clamp_min(1e-8))
            losses.append(nn.functional.cross_entropy(scores[None,:],torch.tensor([y]))+.15*relevance)
        loss=torch.stack(losses).mean();optimizer.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(model.parameters(),1.0,error_if_nonfinite=True);optimizer.step()
        if (step+1)%100==0:print('step',step+1,'loss',float(loss.detach()),flush=True)
    weights={k:v.detach().tolist() for k,v in model.state_dict().items()};model.eval()
    @torch.no_grad()
    def measure(groups):
        rows=[]
        for x,y,row,labels,ident,obs in groups:
            z=model.window((x-mean)/scale); attention=z[...,0].softmax(-1);scores=(attention*(x[...,0]+z[...,1])).sum(-1).tolist()
            ranking=sorted(zip(labels,scores),key=lambda p:(-p[1],p[0]));joined=top_label([(r['label'],r['raw_logit']) for r in row['joined']['ranking']]);avg=top_label(row['mean_centered_ranking']);pred=top_label(ranking);gold=labels[y]
            rows.append({'id':ident,'gold':gold,'joined':joined,'mean':avg,'learned':pred,'learned_raw_ranking':ranking,'observation_only_top':top_label([(r['label'],r['raw_logit']) for r in row['documents'][obs]['outcome']['ranking']]) if obs is not None else None,'gold_observation_attention':float(attention[y,obs]) if obs is not None else None,'document_count':len(row['documents']),'truncated_windows':sum(d['truncated'] for d in row['documents'])})
        return {'questions':len(rows),'joined_correct':sum(r['joined']==r['gold'] for r in rows),'mean_correct':sum(r['mean']==r['gold'] for r in rows),'learned_correct':sum(r['learned']==r['gold'] for r in rows),'observation_only_correct':sum(r['observation_only_top']==r['gold'] for r in rows) if groups[0][-1] is not None else None,'observations':rows}
    train_result,held_result=measure(training),measure(holdout)
    # Freeze all training state before reading the registered regression labels.
    reg=json.loads(a.regression_probe.read_bytes())
    if reg['candidate_sha256']!=hashes['candidate'] or reg['probe_sha256']!=hashes['probe'] or not reg['diagnostic_only'] or reg['formal_qualification']:raise ValueError('Regression diagnostic mismatch')
    groups=[]
    for row in reg['observations']:
        labels=sorted(r['label'] for r in row['joined']['ranking']);groups.append((extract(row,labels),labels.index(row['gold']),row,labels,row['id'],None))
    result=measure(groups)
    if any(digest(getattr(a,k))!=v for k,v in hashes.items()):raise ValueError('Inputs changed')
    report={'schema':1,'development_only':True,'formal_qualification':False,'promotion_eligible':False,'input_sha256':hashes,'regression_probe_sha256':digest(a.regression_probe),'trainer_sha256':digest(Path(__file__)),'training_inventory_sha256':corpus['train_inventory_sha256'],'holdout_inventory_sha256':corpus['holdout_inventory_sha256'],'steps':400,'seed':104,'features':FEATURES,'normalization_mean':mean.tolist(),'normalization_scale':scale.tolist(),'model_weights':weights,'observation_attention_loss_weight':.15,'train':train_result,'holdout':held_result,'regression':result,'limitations':['Existing Kit JEV authored examples, not independent human-reviewed ground truth.','The frozen model may have seen these application families in its previous training; holdout separates only the newly learned aggregator.','The source observation is explicitly delimited, but its relevance does not prove every answer.','No acceptance calibration or production activation; ranking diagnostic only.','Regression labels are loaded only after training; this familiar benchmark is not independent qualification.']}
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2,ensure_ascii=False);f.write('\n')
    for name in ('train','holdout','regression'):print(name,{k:v for k,v in report[name].items() if k!='observations'},flush=True)


if __name__=='__main__':main()
