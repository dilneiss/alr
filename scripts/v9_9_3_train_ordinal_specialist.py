#!/usr/bin/env python3
"""C29: compare nonlinear ordinal heads with and without richer pair features.

Fit only on the repaired development corpus. Both heads use the same legacy
logit residual, fixed optimization budget, and ordinal loss. Export frozen
weights before any Decisions evaluation. No serving activation or calibration.
"""
import argparse
import json
import math
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn

from v9_9_3_train_ordinal_pair_head import decode, digest, ranked_probability_loss
from v9_9_3_train_score_ranker import split_groups, variants
from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_build_ordinal_curriculum import validate
from v9_9_3_build_mixed_relations import key

FEATURE_COUNT = 45


class OrdinalHead(nn.Module):
    def __init__(self, width):
        super().__init__()
        self.net = nn.Sequential(nn.Linear(width, 16), nn.Tanh(), nn.Linear(16, 1))
        nn.init.zeros_(self.net[-1].weight)
        nn.init.zeros_(self.net[-1].bias)

    def forward(self, x):
        return self.net(x).squeeze(-1)


def checked_features(rows, n_levels):
    if len(rows) != n_levels or n_levels < 2 or any(len(r) != FEATURE_COUNT or not all(math.isfinite(v) for v in r) for r in rows):
        raise ValueError('Invalid ordinal pair features')
    return torch.tensor(rows, dtype=torch.float32)


def legacy_logits(x, weights, temp):
    z = x[..., :7] @ weights / temp
    if ((x[:, 5] >= .99) & (x[:, 6] == 0)).any() and (x[:, 6] > 0).any():
        z = z + 2.2*x[:, 5] - 2.8*x[:, 6]
    return z


def probabilities(x, head, mean, scale, weights, temp):
    z = legacy_logits(x, weights, temp)
    if head is not None:
        width = len(mean)
        z = z + head((x[:, :width]-mean)/scale)
    return z.softmax(0)


def metrics(probs, gold):
    best = float(probs.max())
    winners = [i for i, p in enumerate(probs.tolist()) if best-p < 1e-7]
    expected = float(probs @ torch.arange(len(probs), dtype=probs.dtype))
    return dict(modal=winners[0] if len(winners)==1 else None, expected=expected, absolute_error=abs(expected-gold), rps=float(ranked_probability_loss(probs,gold)), nll=float(-probs[gold].clamp_min(1e-15).log()))


def summarize(rows):
    if not rows: raise ValueError('Empty evaluation')
    return dict(questions=len(rows),modal_correct=sum(r['modal']==r['gold'] for r in rows),mae=float(np.mean([r['absolute_error'] for r in rows])),rps=float(np.mean([r['rps'] for r in rows])),nll=float(np.mean([r['nll'] for r in rows])))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('base','corpus','probe','output'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--curriculum',type=Path,help='Additional domain-disjoint synthetic supervision, kept separate in reports')
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    hashes={k:digest(getattr(a,k).read_bytes()) for k in ('base','corpus','probe')}
    spec,_=decode(a.base.read_bytes());corpus=json.loads(a.corpus.read_bytes())
    if corpus.get('development_only') is not True or corpus.get('formal_qualification') is not False or fingerprint(corpus['score_train'])!=corpus['score_inventory_sha256']:raise ValueError('Corpus binding failed')
    train,held,keys=split_groups(corpus['score_train'],104)
    groups=[dict(text=r['text'],levels=lv,gold=r['gold_level'],split=split) for split,rs in [('train',train),('holdout',held)] for r in rs for lv in (variants(r['levels']) if split=='train' else [r['levels']])]
    curriculum_sha=None
    if a.curriculum:
        curriculum_sha=digest(a.curriculum.read_bytes());extra=json.loads(a.curriculum.read_bytes())
        if extra.get('development_only') is not True or extra.get('formal_qualification') is not False or any(fingerprint(extra[s])!=extra[s+'_sha256'] for s in ('train','holdout')):raise ValueError('Curriculum lineage mismatch')
        validate(extra['train'],extra['holdout'])
        prior_texts={key(s) for r in corpus['score_train'] for s in [r['text'],*r['levels']]}
        if prior_texts & {key(s) for split in ('train','holdout') for r in extra[split] for s in [r['text'],*r['levels']]}:raise ValueError('Curriculum overlaps original corpus')
        groups.extend(dict(text=r['text'],levels=r['levels'],gold=r['gold_level'],split='train' if s=='train' else 'curriculum_holdout',curriculum=True,family=r['family']) for s in ('train','holdout') for r in extra[s])
    with tempfile.TemporaryDirectory(prefix='alr-ordinal-specialist-') as tmp:
        path=Path(tmp)/'groups.json';path.write_text(json.dumps(groups,ensure_ascii=False),encoding='utf8')
        res=json.loads(subprocess.check_output([str(a.probe.resolve()),str(a.base.resolve()),str(path)],timeout=180))
        if res['candidate_sha256']!=hashes['base'] or res['request_sha256']!=digest(path.read_bytes()) or len(res['features'])!=len(groups):raise ValueError('Feature capture mismatch')
    features=[checked_features(x,len(g['levels'])) for x,g in zip(res['features'],groups)]
    splits=('train','holdout','curriculum_holdout') if curriculum_sha else ('train','holdout')
    ids={s:[i for i,g in enumerate(groups) if g['split']==s] for s in splits}
    w=torch.tensor(spec['v95']['score_head']['pair_weights'],dtype=torch.float32);temp=max(spec['v95']['score_head']['pair_temp'],.1)
    torch.set_num_threads(2)
    @torch.no_grad()
    def measure(head=None,mean=None,scale=None):
        out={}
        for split,indices in ids.items():
            rows=[]
            for i in indices:
                gold=groups[i]['gold'];v=probabilities(features[i],head,mean,scale,w,temp)
                rows.append(dict(index=i,gold=gold,**metrics(v,gold)))
            out[split]=dict(summary=summarize(rows),observations=rows)
        return out
    baseline=measure();results={}
    for width in (7,FEATURE_COUNT):
        torch.manual_seed(104);rng=np.random.default_rng(104)
        train_features=torch.cat([features[i][:,:width] for i in ids['train']]);mean=train_features.mean(0);scale=train_features.std(0,unbiased=False).clamp_min(.025)
        head=OrdinalHead(width);opt=torch.optim.AdamW(head.parameters(),lr=.002,weight_decay=.03)
        for step in range(400):
            losses=[]
            for idx in rng.choice(ids['train'],size=min(24,len(ids['train'])),replace=False):
                i=int(idx);x=features[i];gold=groups[i]['gold'];residual=head((x[:,:width]-mean)/scale);z=legacy_logits(x,w,temp)+residual;prob=z.softmax(0)
                losses.append(-z.log_softmax(0)[gold]+2*ranked_probability_loss(prob,gold)+.02*residual.square().mean())
            loss=torch.stack(losses).mean();opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(head.parameters(),1.,error_if_nonfinite=True);opt.step()
        head.eval();results[str(width)]=dict(mean=mean.tolist(),scale=scale.tolist(),weights={k:v.detach().tolist() for k,v in head.state_dict().items()},**measure(head,mean,scale))
        print('width',width,{s:results[str(width)][s]['summary'] for s in ids},flush=True)
    if any(digest(getattr(a,k).read_bytes())!=v for k,v in hashes.items()):raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256=hashes,trainer_sha256=digest(Path(__file__).read_bytes()),seed=104,steps=400,feature_count=FEATURE_COUNT,training_rows=len(train),holdout_rows=len(held),training_groups=len(ids['train']),holdout_rubric_sha256=keys,groups_sha256=fingerprint(groups),legacy_weights=w.tolist(),legacy_temp=temp,baseline=baseline,heads=results,limitations=['Only repaired development supervision; holdout is not independent of pretrained weights.','New features are frozen embedding interactions and directional factual relations, not a newly trained backbone.','Uncalibrated offline residual heads; neither serving nor acceptance gates are changed.','Both heads use fixed 400-step fitting; no Decisions labels enter training.'])
    if curriculum_sha:
        if digest(a.curriculum.read_bytes())!=curriculum_sha:raise ValueError('Curriculum changed during fitting')
        report.update(curriculum_sha256=curriculum_sha,curriculum_train_rows=len(extra['train']),curriculum_holdout_rows=len(extra['holdout']),curriculum_train_inventory_sha256=extra['train_sha256'],curriculum_holdout_inventory_sha256=extra['holdout_sha256'])
        report['limitations'].extend(extra['limitations'])
    with a.output.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('baseline',{s:baseline[s]['summary'] for s in ids},flush=True)


if __name__=='__main__':main()
