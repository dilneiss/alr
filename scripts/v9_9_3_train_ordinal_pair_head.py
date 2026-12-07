#!/usr/bin/env python3
"""C27: fit the Score feature combiner, not its acceptance gate.

Use the repaired development inventory and exact Rust features. Optimize a
proper ordinal distribution loss (ranked probability score) in addition to
cross entropy. No evaluation labels, thresholds, temperature or factual
specialist tensors enter fitting. The exported version-2 artifact is research
only and has no new acceptance or interval calibration.
"""
import argparse
import hashlib
import json
import math
import struct
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_train_score_ranker import split_groups, variants


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


def decode(raw):
    if len(raw)<50 or raw[:8]!=b'ALRSR1\0\0' or hashlib.sha256(raw[:-32]).digest()!=raw[-32:]:
        raise ValueError('Invalid artifact integrity')
    version,size,marked=struct.unpack_from('<HII',raw,8)
    length=marked&0x7fffffff
    if version!=2 or not marked&0x80000000 or size!=len(raw)-46 or not 0<length<=size-4:
        raise ValueError('Expected marked version 2 specialist')
    spec=json.loads(raw[18:18+length])
    if not spec['v95']['v96'].get('factual_relation'):
        raise ValueError('Missing isolated factual specialist')
    return spec,raw[18+length:-32]


def replace_pair_weights(raw,weights):
    if len(weights)!=7 or not all(math.isfinite(w) for w in weights):
        raise ValueError('Invalid pair feature weights')
    spec,payload=decode(raw)
    spec['v95']['score_head']['pair_weights']=list(weights)
    spec['v95']['model_tag']='v99_3_ordinal_pair_head_research'
    spec['provenance']['trained_on']='v9_9_3_ordinal_pair_head_repaired_training_only'
    metadata=json.dumps(spec,ensure_ascii=False,separators=(',',':')).encode('utf8')
    body=struct.pack('<I',len(metadata)|0x80000000)+metadata+payload
    output=b'ALRSR1\0\0'+struct.pack('<HI',2,len(body))+body
    return output+hashlib.sha256(output).digest()


def ranked_probability_loss(prob,gold):
    target=(torch.arange(len(prob)-1,device=prob.device)>=gold).to(prob.dtype)
    return (prob.cumsum(0)[:-1]-target).square().mean()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('base','corpus','extractor','out','audit'):p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--steps',type=int,default=400);p.add_argument('--seed',type=int,default=104)
    a=p.parse_args()
    if a.out.exists() or a.audit.exists() or a.steps<1:raise ValueError('Refusing overwrite or invalid steps')
    raw=a.base.read_bytes();spec,_=decode(raw);corpus_raw=a.corpus.read_bytes();corpus=json.loads(corpus_raw)
    if corpus.get('development_only') is not True or corpus.get('formal_qualification') is not False or fingerprint(corpus['score_train'])!=corpus['score_inventory_sha256']:
        raise ValueError('Corpus binding failed')
    train,held,keys=split_groups(corpus['score_train'],a.seed)
    groups=[dict(text=r['text'],levels=levels,gold=r['gold_level'],split=split) for split,rows in [('train',train),('holdout',held)] for r in rows for levels in (variants(r['levels']) if split=='train' else [r['levels']])]
    extractor_sha=digest(a.extractor.read_bytes())
    with tempfile.TemporaryDirectory(prefix='alr-ordinal-pair-') as tmp:
        f=Path(tmp)/'groups.json';f.write_text(json.dumps(groups,ensure_ascii=False),encoding='utf8')
        exact=json.loads(subprocess.check_output([str(a.extractor.resolve()),str(a.base.resolve()),str(f)],timeout=180))
    if len(exact)!=len(groups) or any(len(x)!=len(g['levels']) or any(len(r)!=7 or not all(math.isfinite(v) for v in r) for r in x) for x,g in zip(exact,groups)):raise ValueError('Feature inventory mismatch')
    torch.manual_seed(a.seed);torch.set_num_threads(2);rng=np.random.default_rng(a.seed)
    feats=[torch.tensor(x,dtype=torch.float64) for x in exact];h=spec['v95']['score_head'];base=torch.tensor(h['pair_weights'],dtype=torch.float64);temp=max(h['pair_temp'],.1)
    # Learn dimensionless relative residuals so large legacy feature weights
    # do not dominate the regularizer solely due to units.
    scale=base.abs().clamp_min(1.0);delta=torch.nn.Parameter(torch.zeros_like(base));opt=torch.optim.AdamW([delta],lr=.003,weight_decay=0.)
    train_ids=[i for i,g in enumerate(groups) if g['split']=='train'];held_ids=[i for i,g in enumerate(groups) if g['split']=='holdout']
    def logits(i):
        f=feats[i];z=(f@(base+scale*delta))/temp
        if ((f[:,5]>=.99)&(f[:,6]==0)).any() and (f[:,6]>0).any():z=z+2.2*f[:,5]-2.8*f[:,6]
        return z
    @torch.no_grad()
    def measure(ids):
        rows=[]
        for i in ids:
            z=logits(i);prob=z.softmax(0);gold=groups[i]['gold'];expected=float(prob@torch.arange(len(prob),dtype=prob.dtype));rows.append((int(z.argmax())==gold,abs(expected-gold),float(-prob[gold].clamp_min(1e-15).log()),float(ranked_probability_loss(prob,gold))))
        return dict(n=len(rows),modal_accuracy=float(np.mean([r[0] for r in rows])),ordinal_mae=float(np.mean([r[1] for r in rows])),nll=float(np.mean([r[2] for r in rows])),ranked_probability_score=float(np.mean([r[3] for r in rows])))
    before={k:measure(v) for k,v in [('train',train_ids),('holdout',held_ids)]};print('before',before,flush=True)
    for step in range(a.steps):
        losses=[]
        for i in rng.choice(train_ids,size=min(24,len(train_ids)),replace=False):
            z=logits(int(i));gold=groups[int(i)]['gold'];prob=z.softmax(0)
            losses.append(-z.log_softmax(0)[gold]+2.*ranked_probability_loss(prob,gold))
        loss=torch.stack(losses).mean()+.5*delta.square().sum();opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_([delta],1.,error_if_nonfinite=True);opt.step()
        if (step+1)%100==0:print('step',step+1,'loss',float(loss.detach()),flush=True)
    after={k:measure(v) for k,v in [('train',train_ids),('holdout',held_ids)]};weights=(base+scale*delta.detach()).tolist();out=replace_pair_weights(raw,weights)
    if digest(a.base.read_bytes())!=digest(raw) or digest(a.corpus.read_bytes())!=digest(corpus_raw) or digest(a.extractor.read_bytes())!=extractor_sha:raise ValueError('Inputs changed during training')
    with a.out.open('xb') as f:f.write(out)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=digest(raw),artifact_sha256=digest(out),artifact=a.out.as_posix(),corpus_sha256=digest(corpus_raw),extractor_sha256=extractor_sha,trainer_sha256=digest(Path(__file__).read_bytes()),seed=a.seed,steps=a.steps,training_rows=len(train),holdout_rows=len(held),training_groups=len(train_ids),holdout_rubric_sha256=keys,groups_sha256=fingerprint(groups),before=before,after=after,base_weights=base.tolist(),learned_weights=weights,limitations=['Rubric-disjoint refinement holdout is not independent of pretrained weights; translated rubrics may overlap semantically.','Only the seven Score pair-feature weights change; factual branch and acceptance operating points remain frozen.','New logits are not independently calibrated. Rank and distribution metrics do not qualify serving.'])
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('after',after,flush=True);print('candidate',report['artifact_sha256'],flush=True)


if __name__=='__main__':main()
