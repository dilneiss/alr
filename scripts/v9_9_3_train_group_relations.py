#!/usr/bin/env python3
"""C63: complete evidence-group loss and frozen-correct retention.

Controlled authored development only. Selection and final report use disjoint
families. No C62 held labels enter the fit or selection, no publisher data,
no artifact export and no operating-point change.
"""
import argparse
import collections
import json
from pathlib import Path

import torch
from torch.nn import functional as F

from v9_9_3_train_joint_relations import (AUX, AUTHORED_FIT, BASE_SHA, JointHead,
    RELATIONS, SEED, assess, capture, masked_loss, smoke_rows, targets,
    validate_partitions)
from v9_9_3_build_evidence import source_snapshot
from v9_9_3_build_natural_relation_corpus import fold,sha
from v9_9_3_relation_review_contract import require
from v9_9_3_reconstruct_kit_choice import fingerprint

# New families with a separately named, same-kind distractor. Each family
# describes two independent properties of the primary entity. Entity names
# and properties are authored here, not extracted from the evaluation corpus.
SELECT=(
 ('bell_fixture','en',('The brass bell is suspended.','The brass bell hangs from its hook.','The brass bell is not suspended.','The brass bell rests on the bench.','The brass bell might be suspended.','The brass bell is polished.'),('The brass bell is cracked.','The brass bell has a fracture.','The brass bell is not cracked.','The brass bell has an intact surface.','The brass bell might be cracked.','The brass bell is heavy.')),
 ('garden_cart','en',('The garden cart is loaded.','The garden cart carries a load.','The garden cart is not loaded.','The garden cart is empty.','The garden cart might be loaded.','The garden cart is green.'),('The garden cart is stationary.','The garden cart remains motionless.','The garden cart is not stationary.','The garden cart is moving.','The garden cart may be stationary.','The garden cart has two wheels.')),
 ('bandeja_metal','pt',('A bandeja metálica está limpa.','A bandeja metálica está sem sujeira.','A bandeja metálica não está limpa.','A bandeja metálica está suja.','A bandeja metálica talvez esteja limpa.','A bandeja metálica é oval.'),('A bandeja metálica está fria.','A bandeja metálica está em baixa temperatura.','A bandeja metálica não está fria.','A bandeja metálica está quente.','A bandeja metálica talvez esteja fria.','A bandeja metálica é prateada.')),
 ('caixote_feira','pt',('O caixote de feira está cheio.','O caixote de feira atingiu a capacidade máxima.','O caixote de feira não está cheio.','O caixote de feira tem espaço livre.','O caixote de feira talvez esteja cheio.','O caixote de feira é de madeira.'),('O caixote de feira está seco.','O caixote de feira não tem umidade.','O caixote de feira não está seco.','O caixote de feira está molhado.','O caixote de feira talvez esteja seco.','O caixote de feira é retangular.')),
)
REPORT=(
 ('lantern_hook','en',('The copper lantern is lit.','The copper lantern emits light.','The copper lantern is not lit.','The copper lantern is extinguished.','The copper lantern might be lit.','The copper lantern is ornate.'),('The copper lantern is hanging.','The copper lantern is suspended from a hook.','The copper lantern is not hanging.','The copper lantern sits on a shelf.','The copper lantern may be hanging.','The copper lantern has a handle.')),
 ('model_door','en',('The miniature door is locked.','The miniature door has its lock engaged.','The miniature door is not locked.','The miniature door has its lock disengaged.','The miniature door might be locked.','The miniature door is red.'),('The miniature door is painted.','The miniature door has a coat of paint.','The miniature door is not painted.','The miniature door has bare wood.','The miniature door may be painted.','The miniature door has hinges.')),
 ('roldana_teatro','pt',('A roldana de teatro está girando.','A roldana de teatro está em rotação.','A roldana de teatro não está girando.','A roldana de teatro permanece imóvel.','A roldana de teatro talvez esteja girando.','A roldana de teatro é preta.'),('A roldana de teatro está lubrificada.','A roldana de teatro tem lubrificante aplicado.','A roldana de teatro não está lubrificada.','A roldana de teatro está sem lubrificante.','A roldana de teatro talvez esteja lubrificada.','A roldana de teatro é circular.')),
 ('porta_retratos','pt',('O porta-retratos está apoiado.','O porta-retratos repousa sobre um suporte.','O porta-retratos não está apoiado.','O porta-retratos está sem apoio.','O porta-retratos talvez esteja apoiado.','O porta-retratos é dourado.'),('O porta-retratos está rachado.','O porta-retratos apresenta uma fissura.','O porta-retratos não está rachado.','O porta-retratos está sem fissuras.','O porta-retratos talvez esteja rachado.','O porta-retratos é pequeno.')),
)

FIT_ENTITIES={
 'sundial':('The dial','The spare dial'),
 'film_reel':('The reel','The spare reel'),
 'display_frame':('The frame','The spare frame'),
 'bancada_azulejo':('O azulejo','O azulejo reserva'),
 'oficina_fantoches':('O fantoche','O fantoche reserva'),
 'sala_maquetes':('A caixa','A caixa reserva'),
}
SELECT_ENTITIES={
 'bell_fixture':('The brass bell','The silver bell'),
 'garden_cart':('The garden cart','The spare garden cart'),
 'bandeja_metal':('A bandeja metálica','A bandeja plástica'),
 'caixote_feira':('O caixote de feira','O caixote de depósito'),
}
REPORT_ENTITIES={
 'lantern_hook':('The copper lantern','The iron lantern'),
 'model_door':('The miniature door','The large door'),
 'roldana_teatro':('A roldana de teatro','A roldana de oficina'),
 'porta_retratos':('O porta-retratos','O porta-retratos reserva'),
}
STEPS=240
CHECKPOINTS=(60,120,180,240)
SCALES=(.125,.25,.5,1.)
RECIPES=((1.,1.),(2.,4.)) # (group weight, retention weight), fixed before report


def rows_with_entities(families,entities):
    rows=smoke_rows(families)
    for family,language,a,b in families:
        subject,distractor=entities[family]
        for slot,own in enumerate((a,b)):
            # Both exact polarities about a different entity are neutral
            # relative to the named primary entity; no inference by absence.
            for i in (0,2):
                require(own[i].startswith(subject+' '),'Entity fixture mismatch: '+family)
                premise=distractor+own[i][len(subject):]
                rows.append(dict(id=f'{family}:{slot}:entity:{i}',family=family,language=language,premise=premise,hypothesis=own[0],relation='neutral',aux=dict(same_entity=0,same_predicate=1,observed=1,irrelevance=1,explicit_contradiction=0),kind='other_entity',conflict_group=None))
    return rows


def inventory():
    parts={'fit':rows_with_entities(AUTHORED_FIT,FIT_ENTITIES),'selection':rows_with_entities(SELECT,SELECT_ENTITIES),'holdout':rows_with_entities(REPORT,REPORT_ENTITIES)}
    for a,b in (('fit','selection'),('fit','holdout'),('selection','holdout')):validate_partitions({'fit':parts[a],'holdout':parts[b]})
    return parts


def groups(rows):
    result=collections.defaultdict(list)
    for i,r in enumerate(rows):
        if r['conflict_group'] is not None:result[r['conflict_group']].append(i)
    require(result and all(len(ix)==2 and {rows[i]['relation'] for i in ix}=={'entailment','contradiction'} for ix in result.values()),'Incomplete contrast group')
    return torch.tensor(list(result.values()),dtype=torch.long)


def objective(logits,aux_logits,baseline,y,aux,pairs,group_weight,retention_weight):
    gold=logits.gather(1,y[:,None]).squeeze(1)
    rivals=logits.masked_fill(F.one_hot(y,3).bool(),float('-inf')).max(-1).values
    margins=gold-rivals
    # Penalize the weakest member, rather than allowing an easy positive to
    # compensate for a missed contradictory paraphrase.
    group_loss=F.softplus(1.-margins[pairs].min(-1).values).mean()
    retained=baseline.argmax(-1)==y
    contradiction=retained & (y==2)
    # Keep a positive margin on every originally correct row, emphasizing
    # contradiction. This is a fit-only soft loss, not a safety guarantee.
    keep=F.relu(1.-margins[retained]).square().mean() if retained.any() else logits.sum()*0
    con=F.relu(1.-margins[contradiction]).square().mean() if contradiction.any() else logits.sum()*0
    return masked_loss(logits,aux_logits,y,aux)+group_weight*group_loss+retention_weight*(keep+con)


def paired_metrics(rows,base,pred):
    y,_=targets(rows);old=base.argmax(-1);new=pred.argmax(-1);p=groups(rows)
    old_group=(old[p]==y[p]).all(-1);new_group=(new[p]==y[p]).all(-1)
    return dict(correct=int((new==y).sum()),baseline_correct=int((old==y).sum()),recovered=int(((old!=y)&(new==y)).sum()),regressed=int(((old==y)&(new!=y)).sum()),new_neutral_decisive=int(((y==1)&(old==1)&(new!=1)).sum()),lost_contradictions=int(((y==2)&(old==y)&(new!=y)).sum()),complete_groups=int(new_group.sum()),baseline_complete_groups=int(old_group.sum()),lost_groups=int((old_group&~new_group).sum()),gained_groups=int((~old_group&new_group).sum()),total_groups=len(p))


def eligible(m):
    return m['regressed']==m['new_neutral_decisive']==m['lost_groups']==0 and m['gained_groups']>0 and m['recovered']>0


def train_trials(x,b,y,a,pairs):
    mean=x.mean(0);scale=x.std(0,unbiased=False).clamp_min(.02);z=(x-mean)/scale
    trials=[]
    for group_weight,retention_weight in RECIPES:
        torch.manual_seed(SEED);model=JointHead(x.shape[1]);opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.01)
        # Full batch: a group never gets split across minibatches.
        for step in range(1,STEPS+1):
            r,aux=model(z,b);loss=objective(r,aux,b,y,a,pairs,group_weight,retention_weight)
            opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(model.parameters(),1.,error_if_nonfinite=True);opt.step()
            if step in CHECKPOINTS:
                state={k:v.detach().clone() for k,v in model.state_dict().items()}
                trials.append((dict(group_weight=group_weight,retention_weight=retention_weight,step=step,loss=float(loss.detach())),state))
    return trials,mean,scale


def predict(model,x,b,mean,scale,strength):
    with torch.no_grad():
        logits,aux=model((x-mean)/scale,b);prior=b.clamp_min(1e-8).log()
        return prior+strength*(logits-prior),aux


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('probe','base','output'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();require(not a.output.exists(),'Refuse overwrite');source=source_snapshot();probe_sha=sha(a.probe.read_bytes());require(sha(a.base.read_bytes())==BASE_SHA,'Frozen model mismatch')
    parts=inventory();torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    fr,x,b,ex,fit_pin=capture(a.probe,a.base,parts['fit'],source);require(not ex,'Controlled fit has excluded rows');y,aux=targets(fr);gp=groups(fr)
    trials,mean,scale=train_trials(x,b,y,aux,gp);replay,m2,s2=train_trials(x,b,y,aux,gp)
    require(torch.equal(mean,m2) and torch.equal(scale,s2) and all(m==n and all(torch.equal(v,t[k]) for k,v in state.items()) for (m,state),(n,t) in zip(trials,replay)),'Nondeterministic fitting')
    sr,sx,sb,ex,select_pin=capture(a.probe,a.base,parts['selection'],source);require(not ex,'Controlled selection has excluded rows')
    model=JointHead(x.shape[1]).eval();frontier=[];selected=None;best_key=None
    for i,(meta,state) in enumerate(trials):
        model.load_state_dict(state)
        for strength in SCALES:
            logits,_=predict(model,sx,sb,mean,scale,strength);metrics=paired_metrics(sr,sb,logits);ok=eligible(metrics)
            row=dict(index=i,**meta,strength=strength,metrics=metrics,eligible=ok);frontier.append(row)
            if ok:
                key=(metrics['gained_groups'],metrics['recovered'],-strength,-i)
                if best_key is None or key>best_key:best_key=key;selected=row
    # Never select or tune on the final report. If no candidate meets the
    # contract, evaluate only the frozen baseline there (no rejected trial).
    hr,hx,hb,ex,held_pin=capture(a.probe,a.base,parts['holdout'],source);require(not ex,'Controlled report has excluded rows')
    result={'baseline':paired_metrics(hr,hb,hb),'candidate':None};observations=None
    if selected is not None:
        model.load_state_dict(trials[selected['index']][1]);logits,ap=predict(model,hx,hb,mean,scale,selected['strength']);result['candidate']=paired_metrics(hr,hb,logits);observations=assess(hr,hb,logits,ap,(aux>=0).any(0))
    require(source_snapshot()==source and sha(a.probe.read_bytes())==probe_sha and sha(a.base.read_bytes())==BASE_SHA,'Input identity changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,external_corpus_used=False,artifact_exported=False,source_snapshot_sha256=source,probe_sha256=probe_sha,base_sha256=BASE_SHA,trainer_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=fingerprint(parts),inventory_counts={k:len(v) for k,v in parts.items()},capture_sha256={'fit':fit_pin,'selection':select_pin,'holdout':held_pin},deterministic_retraining=True,steps=STEPS,trial_count=len(frontier),frontier=frontier,selected=selected,holdout=result,holdout_observations=observations,limitations=['Authored synthetic examples and correlated group variants, not independent human annotation. No publisher training or production integration.','Fit-only retention is a soft objective; selection is a strict per-ID diagnostic gate, not production safety.','Different-entity cases test controlled explicit names, not arbitrary coreference. Joint group coverage tests opposing paraphrases for a single hypothesis, not a full Choice execution.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2,sort_keys=True);f.write('\n')
    print(json.dumps(dict(inventory=report['inventory_counts'],trials=len(frontier),eligible=sum(r['eligible'] for r in frontier),selected=selected,holdout=result,best_selection=max(frontier,key=lambda r:(-r['metrics']['regressed'],r['metrics']['gained_groups'],r['metrics']['recovered']))),indent=2))


if __name__=='__main__':main()
