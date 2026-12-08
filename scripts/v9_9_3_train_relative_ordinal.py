#!/usr/bin/env python3
"""Offline ordinal residual experiment on development-only supervision.

The shared head sees candidate-relative features, not candidate identifiers or
positions. Fixed training splits and optimizer seeds are declared before fit.
No Decisions evaluation rows, serving changes, or acceptance tuning.
"""
from __future__ import annotations

import argparse
import json
import tempfile
import subprocess
from pathlib import Path

import numpy as np
import torch
from torch import nn

from v9_9_3_train_ordinal_pair_head import decode, digest
from v9_9_3_train_ordinal_specialist import checked_features, legacy_logits, metrics, summarize
from v9_9_3_train_score_ranker import split_groups, variants
from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_build_ordinal_curriculum import validate
from v9_9_3_build_mixed_relations import key

SEEDS = (101, 102, 103, 104, 105)
STEPS = 200


def relative_features(x):
    centered = x - x.mean(dim=0, keepdim=True)
    # Bounded per-group contrast preserves ties without amplifying tiny noise.
    return centered / centered.square().mean(dim=0, keepdim=True).sqrt().clamp_min(0.05)


def batch_tensors(features, groups, weights, temp):
    n = max(len(x) for x in features)
    x = torch.zeros((len(features), n, 45))
    logits = torch.full((len(features), n), -1e9)
    mask = torch.zeros((len(features), n), dtype=torch.bool)
    gold = torch.tensor([g['gold'] for g in groups])
    for i, row in enumerate(features):
        k = len(row)
        x[i, :k] = relative_features(row)
        logits[i, :k] = legacy_logits(row, weights, temp)
        mask[i, :k] = True
    return x, logits, mask, gold


def absolute_relative_features(relative, features, mask, training_indices):
    """Fit absolute feature normalization on training rows only.

    Relative features cannot distinguish uniformly strong evidence from
    uniformly weak evidence. Preserve both views without including gold or
    candidate positions as inputs. Padding must not contribute to statistics.
    """
    train = torch.cat([features[i] for i in training_indices], dim=0)
    mean = train.mean(0)
    scale = train.std(0, unbiased=False).clamp_min(.025)
    absolute = torch.zeros_like(relative)
    for i, row in enumerate(features):
        absolute[i, :len(row)] = ((row - mean) / scale).clamp(-8., 8.)
    combined = torch.cat((relative, absolute), dim=-1).masked_fill(~mask[..., None], 0.)
    return combined, mean, scale


def paired(before, after):
    if [r['index'] for r in before] != [r['index'] for r in after]:
        raise ValueError('Paired inventory mismatch')
    return dict(
        modal_recovered=[a['index'] for a,b in zip(before,after) if a['modal'] != a['gold'] and b['modal'] == b['gold']],
        modal_regressed=[a['index'] for a,b in zip(before,after) if a['modal'] == a['gold'] and b['modal'] != b['gold']],
        error_worsened=[a['index'] for a,b in zip(before,after) if b['absolute_error'] > a['absolute_error'] + 1e-7],
        error_improved=[a['index'] for a,b in zip(before,after) if a['absolute_error'] > b['absolute_error'] + 1e-7],
    )


def retention_loss(logits, baseline, mask, target):
    """Preserve correct training decisions, without supervising held-out rows."""
    base = baseline.masked_fill(~mask, -1e9)
    candidate = logits.masked_fill(~mask, -1e9)
    gold = target[:, None]
    other = mask & ~torch.zeros_like(mask).scatter_(1, gold, True)
    margin = candidate.gather(1, gold).squeeze(1) - candidate.masked_fill(~other, -1e9).max(1).values
    original_margin = base.gather(1, gold).squeeze(1) - base.masked_fill(~other, -1e9).max(1).values
    correct = original_margin > 0
    required = original_margin.clamp(0., 1.).detach()
    penalty = (required - margin).clamp_min(0.).square()
    return (penalty * correct).sum() / correct.sum().clamp_min(1)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('base','corpus','curriculum','probe','output'):
        p.add_argument('--'+name, type=Path, required=True)
    p.add_argument('--retention', action='store_true', help='Fixed training-only margin retention loss')
    p.add_argument('--absolute-relative', action='store_true', help='Preserve absolute evidence strength alongside candidate-relative features')
    a = p.parse_args()
    if a.output.exists():
        raise ValueError('Refusing overwrite')
    hashes = {k:digest(getattr(a,k).read_bytes()) for k in ('base','corpus','curriculum','probe')}
    spec,_ = decode(a.base.read_bytes())
    corpus = json.loads(a.corpus.read_bytes())
    extra = json.loads(a.curriculum.read_bytes())
    if corpus.get('development_only') is not True or corpus.get('formal_qualification') is not False or fingerprint(corpus['score_train']) != corpus['score_inventory_sha256']:
        raise ValueError('Corpus binding failed')
    if extra.get('development_only') is not True or extra.get('formal_qualification') is not False or any(fingerprint(extra[s]) != extra[s+'_sha256'] for s in ('train','holdout')):
        raise ValueError('Curriculum binding failed')
    validate(extra['train'],extra['holdout'])
    prior = {key(s) for r in corpus['score_train'] for s in (r['text'],*r['levels'])}
    if prior & {key(s) for split in ('train','holdout') for r in extra[split] for s in (r['text'],*r['levels'])}:
        raise ValueError('Overlapping corpora')
    train,held,keys = split_groups(corpus['score_train'],104)
    groups = [dict(text=r['text'],levels=lv,gold=r['gold_level'],split=split) for split,rows in [('train',train),('holdout',held)] for r in rows for lv in (variants(r['levels']) if split=='train' else [r['levels']])]
    groups.extend(dict(text=r['text'],levels=r['levels'],gold=r['gold_level'],split='train' if s=='train' else 'curriculum_holdout',family=r['family']) for s in ('train','holdout') for r in extra[s])
    print('extracting',len(groups),'development groups',flush=True)
    with tempfile.TemporaryDirectory(prefix='alr-relative-ordinal-') as tmp:
        path=Path(tmp)/'groups.json'
        path.write_text(json.dumps([{k:g[k] for k in ('text','levels')} for g in groups],ensure_ascii=False),encoding='utf8')
        request_sha=digest(path.read_bytes())
        capture=json.loads(subprocess.check_output([str(a.probe.resolve()),str(a.base.resolve()),str(path)],timeout=600))
    if capture['candidate_sha256']!=hashes['base'] or capture['request_sha256']!=request_sha or len(capture['features'])!=len(groups):
        raise ValueError('Feature capture binding failed')
    features=[checked_features(x,len(g['levels'])) for x,g in zip(capture['features'],groups)]
    torch.set_num_threads(2)
    head_spec=spec['v95']['score_head']
    weights=torch.tensor(head_spec['pair_weights'],dtype=torch.float32)
    temp=max(head_spec['pair_temp'],.1)
    x,z,mask,gold=batch_tensors(features,groups,weights,temp)
    splits={s:[i for i,g in enumerate(groups) if g['split']==s] for s in ('train','holdout','curriculum_holdout')}
    normalization=None
    if a.absolute_relative:
        x,mean,scale=absolute_relative_features(x,features,mask,splits['train'])
        normalization={'mean':mean.tolist(),'scale':scale.tolist(),'clip':8.0,'fit_split':'train'}
    @torch.no_grad()
    def measure(logits):
        out={}
        for s,indices in splits.items():
            rows=[dict(index=i,gold=groups[i]['gold'],**metrics(logits[i,mask[i]].softmax(0),groups[i]['gold'])) for i in indices]
            out[s]=dict(summary=summarize(rows),observations=rows)
        return out
    baseline=measure(z)
    results={}
    for seed in SEEDS:
        torch.manual_seed(seed)
        rng=np.random.default_rng(seed)
        net=nn.Sequential(nn.Linear(x.shape[-1],16),nn.Tanh(),nn.Linear(16,1))
        nn.init.zeros_(net[-1].weight); nn.init.zeros_(net[-1].bias)
        opt=torch.optim.AdamW(net.parameters(),lr=.002,weight_decay=.03)
        for _ in range(STEPS):
            ids=torch.tensor(rng.choice(splits['train'],size=min(32,len(splits['train'])),replace=False))
            m=mask[ids]; target=gold[ids]; residual=net(x[ids]).squeeze(-1)
            logits=(z[ids]+residual).masked_fill(~m,-1e9)
            prob=logits.softmax(-1)
            cdf=prob.cumsum(-1)
            ordinal_target=(torch.arange(m.shape[1])[None,:]>=target[:,None]).float()
            valid_threshold=m & (torch.arange(m.shape[1])[None,:]<m.sum(-1,keepdim=True)-1)
            rps=((cdf-ordinal_target).square()*valid_threshold).sum(-1)/valid_threshold.sum(-1)
            loss=nn.functional.cross_entropy(logits,target)+2*rps.mean()+.05*(residual.square()*m).sum()/m.sum()
            if a.retention:
                loss=loss+4*retention_loss(logits,z[ids],m,target)
            opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(net.parameters(),1.,error_if_nonfinite=True);opt.step()
        net.eval()
        with torch.no_grad():
            after=measure((z+net(x).squeeze(-1)).masked_fill(~mask,-1e9))
        results[str(seed)]={'weights':{k:v.detach().tolist() for k,v in net.state_dict().items()},'metrics':after,'paired':{s:paired(baseline[s]['observations'],after[s]['observations']) for s in splits}}
        print(seed,{s:after[s]['summary'] for s in splits},flush=True)
    if any(digest(getattr(a,k).read_bytes())!=v for k,v in hashes.items()):
        raise ValueError('Inputs changed during experiment')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256=hashes,trainer_sha256=digest(Path(__file__).read_bytes()),group_sha256=fingerprint(groups),request_sha256=request_sha,holdout_rubric_sha256=keys,optimizer_seeds=SEEDS,steps=STEPS,baseline=baseline,results=results,limitations=['Five optimizer seeds on a fixed development split and one backbone, not five independently trained models.','No protected evaluation, serving activation, or calibration.','Synthetic presentation variants are correlated; holdouts are not independent human review.'])
    report['retention_loss_weight']=4 if a.retention else 0
    report['feature_view']='relative+absolute' if a.absolute_relative else 'relative'
    report['feature_width']=x.shape[-1]
    report['absolute_normalization']=normalization
    with a.output.open('x',encoding='utf8') as f:
        json.dump(report,f,indent=2,allow_nan=False);f.write('\n')
    print('baseline',{s:baseline[s]['summary'] for s in splits},flush=True)


if __name__=='__main__':
    main()
