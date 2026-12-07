#!/usr/bin/env python3
"""Learn a research-only document selector from new synthetic policy families.

No registered regression label enters fitting or model selection. The frozen
Rust model supplies candidate-window features. The tiny learned aggregator is
evaluated offline; it is not a serving route or an acceptance calibrator.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn

from v9_9_3_eval_choice_document_windows import digest, validate_rankings, top_label

# Each family has mutually exclusive observed states and three specified
# actions. Reserved families use distinct subjects, conditions and actions.
# These are authored synthetic labels, not independently reviewed evidence.
FAMILIES = {
    'train': [
        ('en','museum','the sculpture is intact','the sculpture has superficial damage','the sculpture has structural damage','keep on display','request surface conservation','move to protective storage'),
        ('en','printing','the ink reservoir is full','the ink reservoir is low','the ink reservoir is empty','continue the print run','prepare an ink refill','pause printing for replenishment'),
        ('en','orchard','the soil is sufficiently moist','the soil is dry','the soil is waterlogged','maintain the irrigation schedule','start supplementary irrigation','suspend watering and inspect drainage'),
        ('en','bakery','the oven has normal temperature','the oven is too cold','the oven is overheating','continue baking','adjust the heating setting','stop the oven for inspection'),
        ('en','library','the returned book is complete','the returned book has a torn cover','the returned book has missing pages','return to the shelf','send for cover repair','replace the incomplete book'),
        ('en','greenhouse','the ventilation fan is working','the ventilation fan runs slowly','the ventilation fan has stopped','maintain ventilation','schedule fan maintenance','arrange urgent fan replacement'),
        ('pt','ceramica','a peça cerâmica está intacta','a peça cerâmica apresenta fissuras superficiais','a peça cerâmica apresenta fratura completa','embalar a peça','encaminhar para acabamento','separar para descarte'),
        ('pt','viveiro','a muda está saudável','a muda apresenta folhas amareladas','a muda está morta','manter no viveiro','solicitar avaliação agronômica','retirar a muda'),
        ('pt','lavanderia','o tecido está limpo','o tecido apresenta manchas','o tecido apresenta rasgos','dobrar e armazenar','encaminhar para nova lavagem','enviar para reparo'),
        ('pt','marcenaria','a porta está alinhada','a porta apresenta desalinhamento leve','a porta apresenta quebra na dobradiça','liberar a montagem','ajustar o alinhamento','substituir a dobradiça'),
        ('pt','laboratorio','a amostra está preservada','a amostra apresenta contaminação','a amostra foi perdida','prosseguir com análise','isolar para revisão','solicitar nova coleta'),
        ('pt','horta','a planta está hidratada','a planta está murcha','a planta está encharcada','manter o manejo','reforçar a irrigação','interromper a irrigação'),
    ],
    'holdout': [
        ('en','theater','the stage curtain is intact','the stage curtain has a small tear','the stage curtain is detached','open the stage','schedule textile repair','close the stage for replacement'),
        ('en','warehouse','the pallet is stable','the pallet is leaning','the pallet has collapsed','continue storage','request load adjustment','cordon off the pallet area'),
        ('pt','tipografia','a guilhotina funciona normalmente','a guilhotina apresenta desalinhamento','a guilhotina está travada','continuar o corte','solicitar regulagem','interromper o corte'),
        ('pt','observatorio','o telescópio está calibrado','o telescópio apresenta erro de foco','o telescópio está inoperante','prosseguir com observação','ajustar o foco','encaminhar para manutenção'),
    ],
}

FEATURES = ['centered_logit','dense_cosine','relative_cosine','maxsim','relative_maxsim','relation_signal','relative_relation','role_penalty','relevance','is_policy','token_fraction','local_top','local_margin']


def inventory(split):
    rng=np.random.default_rng(104 if split=='train' else 991)
    output=[]
    for lang,family,*values in FAMILIES[split]:
        conditions,actions=values[:3],values[3:]
        for state in range(3):
            for variant in range(2):
                labels=[f'opt_{v}' for v in rng.permutation(3)]
                subject=f'fixture-{family}-{state}-{variant}'
                def sentence(i):
                    return (f'{actions[i]} when {conditions[i]}' if lang=='en' else f'{actions[i]} quando {conditions[i]}')
                criteria={labels[i]:sentence(i) for i in range(3)}
                rule_text=[(f'The documented procedure requires staff to {actions[i]} if {conditions[i]}.' if lang=='en' else f'O procedimento documentado orienta a {actions[i]} se {conditions[i]}.') for i in range(3)]
                observed=(f'Current inspection confirms that {conditions[state]}.' if lang=='en' else f'A inspeção atual confirma que {conditions[state]}.') if variant==0 else conditions[state].capitalize()+'.'
                other=(state+1)%3
                historical=(f'The previous training scenario described a different case in which {conditions[other]}.' if lang=='en' else f'O exercício anterior descreveu outro caso em que {conditions[other]}.')
                # Every source is unverified in this research probe. The label
                # follows the authored current fact, not the historical note.
                texts=[('policy_document',t) for t in rule_text]+[('inspection_record',observed),('document',historical)]
                if variant==1:
                    texts.append(('document','The records are archived for routine review.' if lang=='en' else 'Os registros são arquivados para revisão rotineira.'))
                records=[dict(id=f'e_{i}',source_type=kind,subject_id=subject,trust_tier='unverified',excerpt=text) for i,(kind,text) in enumerate(texts)]
                rng.shuffle(records)
                request={'reference_time':'2026-12-01T00:00:00Z','profile':'balanced','evidence':records,'questions':{'routing':{'type':'choice','criteria':criteria,'instructions':'Select the applicable procedure using the current observation.' if lang=='en' else 'Selecione o procedimento aplicável com base na observação atual.'}}}
                output.append({'id':subject,'family':family,'language':lang,'request':request,'gold':labels[state]})
    return output


def extract(row, labels):
    validate_rankings(row,labels)
    if not row['documents']:
        raise ValueError('Cannot aggregate empty evidence')
    docs=[]
    for d in row['documents']:
        rank=d['outcome']['ranking']; by={r['label']:r for r in rank}
        mean=lambda k:sum(r[k] for r in rank)/len(rank)
        top=rank[0]['raw_logit']; second=rank[1]['raw_logit'] if len(rank)>1 else top
        rows=[]
        for label in labels:
            c=by[label]
            rows.append([c['raw_logit']-mean('raw_logit'),c['dense_cosine'],c['dense_cosine']-mean('dense_cosine'),c['maxsim_coverage'],c['maxsim_coverage']-mean('maxsim_coverage'),c['relation_signal'],c['relation_signal']-mean('relation_signal'),c['role_penalty'],d['relevance'],float(d['source_type']=='policy_document'),min(d['tokens']/max(1,row['token_budget']),1.0),float(label==rank[0]['label'] and top-second>=1e-4),c['raw_logit']-max((r['raw_logit'] for r in rank if r['label']!=label),default=top)])
        docs.append(rows)
    return torch.tensor(docs,dtype=torch.float32).transpose(0,1)  # K,D,F


class Aggregator(nn.Module):
    def __init__(self):
        super().__init__()
        self.window=nn.Sequential(nn.Linear(len(FEATURES),16),nn.Tanh(),nn.Linear(16,2))

    def forward(self,x,raw):
        # Candidate-conditioned, permutation-invariant attention across records.
        values=self.window(x)
        attention=values[...,0].softmax(dim=-1)
        scores=raw[...,0]+values[...,1]
        return (attention*scores).sum(dim=-1)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--probe',type=Path,required=True);p.add_argument('--candidate',type=Path,required=True)
    p.add_argument('--regression-probe',type=Path,required=True);p.add_argument('--output',type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    torch.manual_seed(104);torch.set_num_threads(2)
    candidate_sha,probe_sha=digest(a.candidate),digest(a.probe)
    train,held=inventory('train'),inventory('holdout')
    assert not {r['family'] for r in train}&{r['family'] for r in held}
    # Freeze generated inventories before evaluating any regression labels.
    inv_hash=lambda rows:hashlib.sha256(json.dumps(rows,sort_keys=True,ensure_ascii=False,separators=(',',':')).encode()).hexdigest()
    training_hash,holdout_hash=inv_hash(train),inv_hash(held)
    def capture(items):
        out=[]
        with tempfile.TemporaryDirectory(prefix='alr-choice-train-') as tmp:
            path=Path(tmp)/'request.json'
            for item in items:
                path.write_text(json.dumps(item['request'],ensure_ascii=False),encoding='utf-8')
                res=json.loads(subprocess.check_output([str(a.probe.resolve()),str(a.candidate.resolve()),str(path)],encoding='utf-8',timeout=60))
                if res['candidate_sha256']!=candidate_sha or res['request_sha256']!=digest(path) or not res['result']['research_only'] or res['result']['action_authorized']:
                    raise ValueError('Probe binding failed')
                row=res['result']['questions']['routing'];labels=sorted(item['request']['questions']['routing']['criteria'])
                out.append((extract(row,labels),labels.index(item['gold']),row,labels,item['id']))
        return out
    training,holdout=capture(train),capture(held)
    print('captured',len(training),len(holdout),flush=True)
    all_train=torch.cat([x.reshape(-1,len(FEATURES)) for x,_,_,_,_ in training])
    mean=all_train.mean(0);scale=all_train.std(0,unbiased=False).clamp_min(0.05)
    model=Aggregator();optimizer=torch.optim.AdamW(model.parameters(),lr=0.003,weight_decay=0.02)
    rng=np.random.default_rng(104)
    # Fixed budget; no holdout selection or evaluation-driven changes.
    for step in range(400):
        sample=rng.choice(len(training),size=min(12,len(training)),replace=False)
        losses=[]
        for i in sample:
            x,y,*_=training[int(i)];scores=model((x-mean)/scale,x)
            losses.append(nn.functional.cross_entropy(scores[None,:],torch.tensor([y])))
        loss=torch.stack(losses).mean();optimizer.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(model.parameters(),1.0,error_if_nonfinite=True);optimizer.step()
        if (step+1)%100==0: print('step',step+1,'loss',float(loss.detach()),flush=True)
    weights={k:v.detach().tolist() for k,v in model.state_dict().items()}
    model.eval()
    @torch.no_grad()
    def measure(groups):
        rows=[]
        for x,y,row,labels,ident in groups:
            scores=model((x-mean)/scale,x).tolist()
            ranking=sorted(zip(labels,scores),key=lambda z:(-z[1],z[0]))
            joined=top_label([(v['label'],v['raw_logit']) for v in row['joined']['ranking']]); avg=top_label(row['mean_centered_ranking']);pred=top_label(ranking);gold=labels[y]
            rows.append(dict(id=ident,gold=gold,joined=joined,mean=avg,learned=pred,learned_raw_ranking=ranking))
        return dict(questions=len(rows),joined_correct=sum(r['joined']==r['gold'] for r in rows),mean_correct=sum(r['mean']==r['gold'] for r in rows),learned_correct=sum(r['learned']==r['gold'] for r in rows),observations=rows)
    train_result,holdout_result=measure(training),measure(holdout)
    # Regression labels are first loaded here, after training and weight freeze.
    regression=json.loads(a.regression_probe.read_bytes())
    if regression['candidate_sha256']!=candidate_sha or regression['probe_sha256']!=probe_sha or not regression['diagnostic_only']:
        raise ValueError('Regression probe mismatch')
    groups=[]
    for row in regression['observations']:
        labels=sorted(r['label'] for r in row['joined']['ranking']);groups.append((extract(row,labels),labels.index(row['gold']),row,labels,row['id']))
    reg_result=measure(groups)
    if digest(a.candidate)!=candidate_sha or digest(a.probe)!=probe_sha:raise ValueError('Inputs changed')
    report={'schema':1,'development_only':True,'formal_qualification':False,'promotion_eligible':False,'candidate_sha256':candidate_sha,'probe_sha256':probe_sha,'regression_probe_sha256':digest(a.regression_probe),'trainer_sha256':digest(Path(__file__)),'training_inventory_sha256':training_hash,'holdout_inventory_sha256':holdout_hash,'train_families':len(FAMILIES['train']),'holdout_families':len(FAMILIES['holdout']),'steps':400,'seed':104,'features':FEATURES,'normalization_mean':mean.tolist(),'normalization_scale':scale.tolist(),'model_weights':weights,'train':train_result,'holdout':holdout_result,'regression':reg_result,'limitations':['Synthetic training and held-out family tests are not independent human-reviewed data.','No calibrated acceptance probability or end-to-end serving decision is produced.','Offline Python learned aggregation; Rust runtime remains unchanged.','Regression labels are loaded after training and never used for fitting.']}
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2,ensure_ascii=False);f.write('\n')
    for k in ['train','holdout','regression']:print(k,{x:y for x,y in report[k].items() if x!='observations'},flush=True)


if __name__=='__main__':main()
