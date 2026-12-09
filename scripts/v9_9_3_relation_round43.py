#!/usr/bin/env python3
"""Research: direct bilingual relation classification and criterion retrieval.

Freeze train/dev/test inventories before feature extraction. Compare the three
existing round-42 heads with direct relation and retrieval heads. No main
benchmark, production activation, or sealed-final partition is accessed.
"""
from __future__ import annotations

import argparse
import collections
import hashlib
import json
import math
import random
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_train_external_criterion_round42 import (
    LABELS, PT_LEVELS, digest, norm, read_csv, read_jsonl, hotpot_groups,
)
from v9_9_3_train_record_criterion_research import JointHead, legacy, sha

ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / 'target/round42/data'
BLIND = ROOT / 'target/round42/blind'
BASE = ROOT / 'models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1'
SEEDS = (101, 104, 107)
FEATURE_DIM = 45
torch.set_num_threads(2)


def json_bytes(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':'), allow_nan=False).encode('utf-8')


def checked(path, expected):
    if sha(path) != expected:
        raise ValueError(f'Identity mismatch: {path.name}')
    return path


def select(rows, limit, key):
    buckets = collections.defaultdict(list)
    for row in rows:
        buckets[key(row)].append(row)
    return [row for name in sorted(buckets, key=str) for row in sorted(buckets[name], key=lambda r: digest(r['id']))[:limit]]


def nli_row(identifier, lang, premise, claim, label):
    return dict(id=identifier, language=lang, records=[premise], claim=claim, gold=label, target=0)


def freeze(out):
    import pyarrow.parquet as pq
    if out.exists():
        raise FileExistsError(out)
    dm = json.loads((DATA/'manifest.json').read_bytes())
    bm = json.loads((BLIND/'manifest.json').read_bytes())
    checked(DATA/'manifest.json', bm['data_manifest_sha256'])
    for artifact in bm['artifacts'].values():
        checked(ROOT/Path(artifact['path']), artifact['sha256'])
    for name, item in dm['sources']['inferbr']['splits'].items():
        checked(DATA/f'inferbr/{name}.csv', item['sha256'])
    hot_train = checked(DATA/'hotpotqa/distractor_train_sample.jsonl', dm['sources']['hotpotqa']['training']['sha256'])
    hot_test = checked(DATA/'hotpotqa/distractor_validation.jsonl', dm['sources']['hotpotqa']['validation']['sha256'])
    snli_path = ROOT/'data/datasets/raw/snli/train-cdb5c3d5.parquet'
    snli_manifest = json.loads((ROOT/'data/datasets/manifests/snli.json').read_bytes())
    checked(snli_path, snli_manifest['files'][0]['sha256'])

    def pt_rows(part):
        return [nli_row(f'pt:{part}:{i}', 'pt-BR', r['premise'].strip(), r['hypothesis'].strip(), LABELS[r['reviwers_output']])
                for i, r in enumerate(read_csv(DATA/f'inferbr/{part}.csv'))
                if r.get('low_quality') == 'N' and r.get('reviwers_output') in LABELS
                and r['premise'].strip() and r['hypothesis'].strip()]

    def texts(rows):
        return {norm(t) for r in rows for t in (r['claim'], *r['records'])}

    def disjoint(rows, forbidden):
        return [r for r in rows if not any(norm(t) in forbidden for t in (r['claim'], *r['records']))]

    pt_pool, pt_dev, pt_test = (pt_rows(part) for part in ('train', 'val', 'test'))
    pt_train = select(disjoint(pt_pool, texts(pt_dev)), 900, lambda r: r['gold'])
    # The full previous train/calibration pools are excluded, not merely the
    # current sampled training rows. No test labels enter fitting or calibration.
    pt_test_clean = disjoint(pt_test, texts(pt_pool + pt_dev))
    if len(pt_test_clean) < 100:
        raise ValueError('Insufficient text-disjoint Portuguese holdout')
    en_train_pool, en_dev_pool = [], []
    # Sample deterministically by premise, keeping a separate internal dev pool.
    # SNLI's registered labels: entailment=0, neutral=1, contradiction=2.
    for batch in pq.ParquetFile(snli_path).iter_batches(batch_size=8192):
        for r in batch.to_pylist():
            if r['label'] not in (0, 1, 2) or not r['premise'] or not r['hypothesis']:
                continue
            p, h = r['premise'].strip(), r['hypothesis'].strip()
            partition = int(digest(norm(p))[:8], 16) % 100
            if partition >= 4:
                continue
            row = nli_row('snli:'+digest(p+'\0'+h), 'en', p, h, 2-r['label'])
            (en_dev_pool if partition == 0 else en_train_pool).append(row)
    en_dev = select(list({r['id']:r for r in en_dev_pool}.values()), 160, lambda r:r['gold'])
    en_train = select(disjoint(list({r['id']:r for r in en_train_pool}.values()), texts(en_dev)), 900, lambda r:r['gold'])
    train = pt_train + en_train
    dev = pt_dev + en_dev
    assert not texts(train) & texts(dev)

    # HANS is binary entailment/non-entailment, not contradiction gold.
    hans = []
    for row in read_jsonl(BLIND/'hans_test.jsonl'):
        claim = row['levels'][2].split(': ', 1)[1]
        item = nli_row(row['id'], 'en', row['records'][0], claim, int(row['metadata']['expected_entailment']))
        item['heuristic'] = row['metadata']['heuristic']
        hans.append(item)
    hans_clean = select(disjoint(hans, texts(train+dev)), 200, lambda r:(r['heuristic'], r['gold']))
    assert len(hans_clean) >= 1000

    # Retrieval: the question alone is the criterion, never the gold document
    # title. Multiple annotated facts are represented as separate rank groups.
    # Restrict external test groups to questions with supporting titles absent
    # from every document in the entire training sample (including distractors).
    tr, te = read_jsonl(hot_train), read_jsonl(hot_test)
    training_titles = {norm(t) for r in tr for t in r['context']['title']}
    training_questions = {norm(r['question']) for r in tr}
    by_id = {r['id']:r for r in tr+te}
    if len(by_id) != len(tr)+len(te):
        raise ValueError('Overlapping HotpotQA question IDs')

    def retrieval(groups):
        return [dict(id=g['id'], language='en', records=g['records'], claim=by_id[g['question_id']]['question'],
                     target=g['target'], gold=1, legacy_levels=g['levels'], question_id=g['question_id']) for g in groups]

    internal_dev_ids = {r['id'] for r in tr if int(digest('round43:'+r['id'])[:8], 16)%5 == 0}
    rdev = select(retrieval(hotpot_groups(tr,'round43_dev',allowed_ids=internal_dev_ids)), 300, lambda r:0)
    dev_q = {r['question_id'] for r in rdev}
    dev_docs = {norm(t) for q in dev_q for t in by_id[q]['context']['title']}
    eligible_tr = {r['id'] for r in tr if r['id'] not in internal_dev_ids and not ({norm(t) for t in r['supporting_facts']['title']} & dev_docs)}
    rtrain = select(retrieval(hotpot_groups(tr,'round43_train',allowed_ids=eligible_tr)), 1800, lambda r:0)
    assert not {r['question_id'] for r in rtrain} & dev_q
    eligible_te = {r['id'] for r in te if norm(r['question']) not in training_questions and not ({norm(t) for t in r['supporting_facts']['title']} & training_titles)}
    rtest = select(retrieval(hotpot_groups(te,'round43_external',allowed_ids=eligible_te)), 600, lambda r:0)
    if min(len(rtrain),len(rdev),len(rtest)) < 100:
        raise ValueError('Insufficient HotpotQA disjoint groups')
    inventories = dict(nli_train=train, nli_dev=dev, inferbr_test=pt_test_clean, hans_test=hans_clean,
                       retrieval_train=rtrain, retrieval_dev=rdev, retrieval_test=rtest)
    out.mkdir(parents=True)
    artifacts = {}
    for name, rows in inventories.items():
        path = out/(name+'.jsonl')
        assert len({r['id'] for r in rows}) == len(rows)
        with path.open('xb') as f:
            for row in rows:
                f.write(json_bytes(row)+b'\n')
        artifacts[name] = dict(rows=len(rows), sha256=sha(path))
    manifest = dict(schema='alr.round43.relation-frozen.v1', frozen_before_predictions=True,
                    main_benchmark_used=False, sealed_final_accessed=False, source_manifest_sha256=sha(DATA/'manifest.json'),
                    prior_blind_manifest_sha256=sha(BLIND/'manifest.json'), snli_train_sha256=sha(snli_path),
                    artifacts=artifacts, inferbr_test_original=len(pt_test), inferbr_test_text_disjoint=len(pt_test_clean),
                    hotpot_test_eligible_questions=len(eligible_te), hotpot_training_context_titles=len(training_titles),
                    hans_sample_rule='200 per heuristic and label, sorted by SHA-256 ID; exact train/dev text exclusion',
                    limitations=['Backbone pretraining contamination is not established absent.',
                                 'Hotpot supporting-title disjointness is not full document-context disjointness.',
                                 'External gold is independently authored; this is not human qualification of ALR Decisions.'])
    (out/'manifest.json').write_bytes(json_bytes(manifest)+b'\n')
    print(json.dumps(manifest, indent=2)); print('manifest_sha256', sha(out/'manifest.json'), flush=True)


def capture(rows, extractor, *, wrapped=False):
    requests, indices = [], []
    for row in rows:
        if wrapped:
            levels = row.get('legacy_levels') or ([s.format(hypothesis=row['claim']) for s in PT_LEVELS] if row['language']=='pt-BR' else [
                f"The premise contradicts the hypothesis: {row['claim']}",
                f"The premise is neutral with respect to the hypothesis: {row['claim']}",
                f"The premise entails the hypothesis: {row['claim']}"])
        else:
            levels = [row['claim']]
        ix = []
        for rec in row['records']:
            ix.append(len(requests)); requests.append(dict(text=rec, levels=levels))
        indices.append(ix)
    rows_out, hashes = [], []
    for start in range(0,len(requests),256):
        part = requests[start:start+256]
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)/'requests.json'; p.write_bytes(json_bytes(part))
            request_sha = sha(p)
            result = json.loads(subprocess.check_output([str(extractor),str(BASE),str(p)],timeout=180))
        if result['candidate_sha256'] != sha(BASE) or result['request_sha256'] != request_sha or len(result['features']) != len(part):
            raise ValueError('Feature identity mismatch')
        for req, feat in zip(part,result['features']):
            x = torch.tensor(feat,dtype=torch.float32)
            if x.shape != (len(req['levels']),FEATURE_DIM) or not x.isfinite().all():
                raise ValueError('Feature shape mismatch')
            rows_out.append(x)
        hashes.append(request_sha)
    return [torch.stack([rows_out[i] for i in ix]) for ix in indices], hashes


def calibration(logits, gold):
    return min((.5+i*.05 for i in range(51)),key=lambda t:float(F.cross_entropy(logits/t,gold)))


def direct_metrics(probs, gold, binary=False):
    if binary:
        probs = torch.stack((probs[:,0]+probs[:,1],probs[:,2]),1)
    pred = probs.argmax(1); good = pred==gold
    brier=(probs-F.one_hot(gold,probs.shape[1])).square().sum(1).mean()
    return dict(correct=int(good.sum()), count=len(gold), accuracy=float(good.float().mean()),
                nll=float(-probs[torch.arange(len(gold)),gold].clamp_min(1e-12).log().mean()),brier=float(brier),
                confusion=[[int(((gold==i)&(pred==j)).sum()) for j in range(probs.shape[1])] for i in range(probs.shape[1])])


def transitions(before, after, gold, binary=False):
    def pred(p):
        return (torch.stack((p[:,0]+p[:,1],p[:,2]),1) if binary else p).argmax(1)
    a,b=pred(before)==gold,pred(after)==gold
    return dict(recovered=int((~a&b).sum()),regressed=int((a&~b).sum()),retained=int((a&b).sum()))


class RelationHead(nn.Module):
    def __init__(self, kind):
        super().__init__(); self.kind=kind
        self.head=nn.Linear(FEATURE_DIM,3) if kind=='linear' else nn.Sequential(nn.Linear(FEATURE_DIM,48),nn.Tanh(),nn.Linear(48,3))
        last=self.head if kind=='linear' else self.head[-1]
        nn.init.zeros_(last.weight); nn.init.zeros_(last.bias)

    def forward(self,x,base):
        return base+3*torch.tanh(self.head(x))


def base_logits(x):
    # Native factual relation head is entailment, neutral, contradiction.
    return x[:,[9,8,7]].clamp_min(1e-8).log()


def fit_relations(train,dev,train_rows,dev_rows,steps):
    x=torch.stack([v[0,0] for v in train]); d=torch.stack([v[0,0] for v in dev])
    y=torch.tensor([r['gold'] for r in train_rows]); dy=torch.tensor([r['gold'] for r in dev_rows])
    mu=x.mean(0); scale=x.std(0,unbiased=False).clamp_min(.025)
    xx=((x-mu)/scale).clamp(-8,8); dd=((d-mu)/scale).clamp(-8,8)
    bx,bd=base_logits(x),base_logits(d)
    strata=collections.defaultdict(list)
    for i,r in enumerate(train_rows): strata[(r['language'],r['gold'])].append(i)
    models=[]
    for kind in ('linear','mlp'):
        for seed in SEEDS:
            torch.manual_seed(seed); rng=np.random.default_rng(seed)
            model=RelationHead(kind); opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.02)
            for _ in range(steps):
                ix=torch.tensor([i for group in strata.values() for i in rng.choice(group,16,replace=len(group)<16)])
                logits=model(xx[ix],bx[ix]); correct=bx[ix].argmax(1)==y[ix]
                loss=F.cross_entropy(logits,y[ix]); residual=(logits-bx[ix]).square().mean()
                if correct.any():
                    loss=loss+1.5*F.kl_div(logits[correct].log_softmax(1),bx[ix][correct].softmax(1),reduction='batchmean')
                opt.zero_grad(); (loss+.03*residual).backward(); torch.nn.utils.clip_grad_norm_(model.parameters(),1.); opt.step()
            with torch.no_grad():
                logit=model(dd,bd); temp=calibration(logit,dy); metric=direct_metrics((logit/temp).softmax(1),dy)
            models.append((kind,seed,model,mu,scale,temp,metric))
            print('relation',kind,seed,metric['accuracy'],flush=True)
    return models


class RetrievalHead(nn.Module):
    def __init__(self, kind):
        super().__init__(); self.kind=kind
        self.head=nn.Linear(FEATURE_DIM,1) if kind=='linear' else nn.Sequential(nn.Linear(FEATURE_DIM,32),nn.Tanh(),nn.Linear(32,1))
        last=self.head if kind=='linear' else self.head[-1]
        nn.init.zeros_(last.weight); nn.init.zeros_(last.bias)

    def forward(self,x,base):
        return base+3*torch.tanh(self.head(x).squeeze(-1))


def fit_retrieval(train,dev,train_rows,dev_rows,steps):
    x=torch.stack([v[:,0] for v in train]); d=torch.stack([v[:,0] for v in dev])
    y=torch.tensor([r['target'] for r in train_rows]); dy=torch.tensor([r['target'] for r in dev_rows])
    mu=x.reshape(-1,FEATURE_DIM).mean(0); scale=x.reshape(-1,FEATURE_DIM).std(0,unbiased=False).clamp_min(.025)
    xx=((x-mu)/scale).clamp(-8,8); dd=((d-mu)/scale).clamp(-8,8)
    # Frozen relevance features are a ranking prior, not entailment.
    bx=x[...,1]+x[...,2]; bd=d[...,1]+d[...,2]
    models=[]
    for kind in ('linear','mlp'):
        for seed in SEEDS:
            torch.manual_seed(seed); rng=np.random.default_rng(seed)
            model=RetrievalHead(kind); opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.02)
            for _ in range(steps):
                ix=torch.tensor(rng.choice(len(x),64,replace=False)); logits=model(xx[ix],bx[ix]); good=bx[ix].argmax(1)==y[ix]
                loss=F.cross_entropy(logits,y[ix])
                if good.any(): loss=loss+F.kl_div(logits[good].log_softmax(1),bx[ix][good].softmax(1),reduction='batchmean')
                opt.zero_grad(); (loss+.03*(logits-bx[ix]).square().mean()).backward(); torch.nn.utils.clip_grad_norm_(model.parameters(),1.); opt.step()
            with torch.no_grad(): metric=direct_metrics(model(dd,bd).softmax(1),dy)
            models.append((kind,seed,model,mu,scale,1.,metric)); print('retrieval',kind,seed,metric['accuracy'],flush=True)
    return models


def old_predictions(features, heads, weights, temperature):
    nr=max(len(x) for x in features); nc=max(x.shape[1] for x in features)
    x=torch.zeros(len(features),nr,nc,FEATURE_DIM); z=torch.zeros(len(features),nr,nc)
    rm=torch.zeros(len(features),nr,dtype=torch.bool); cm=torch.zeros(len(features),nc,dtype=torch.bool)
    for i,v in enumerate(features):
        r,c=v.shape[:2]; x[i,:r,:c]=v; rm[i,:r]=True; cm[i,:c]=True
        for j in range(r): z[i,j,:c]=legacy(v[j],weights,temperature)
    mask=rm[...,None]&cm[:,None,:]
    def contrast(dim):
        m=mask[...,None]; n=m.sum(dim,keepdim=True).clamp_min(1)
        centered=(x-(x*m).sum(dim,keepdim=True)/n)*m
        return centered/(centered.square().sum(dim,keepdim=True)/n).sqrt().clamp_min(.05)
    out={}
    for name,h in heads.items():
        mu=torch.tensor(h['normalization']['mean']); scale=torch.tensor(h['normalization']['scale'])
        xx=torch.cat((((x-mu)/scale).clamp(-8,8),contrast(2),contrast(1)),-1)*mask[...,None]
        model=JointHead(FEATURE_DIM); model.load_state_dict({k:torch.tensor(v) for k,v in h['weights'].items()},strict=True)
        with torch.no_grad(): lp,record,*_=model(xx,z,rm,cm)
        out[name]=((lp/h['temperature']).softmax(1),record.softmax(1))
    return out


def run(out, extractor, expected, steps):
    checked(out/'manifest.json',expected); manifest=json.loads((out/'manifest.json').read_bytes())
    rows={k:read_jsonl(checked(out/(k+'.jsonl'),v['sha256'])) for k,v in manifest['artifacts'].items()}
    if any(len(rows[k])!=v['rows'] for k,v in manifest['artifacts'].items()): raise ValueError('Row count mismatch')
    if (out/'results.json').exists(): raise FileExistsError('Experiment already scored')
    base_sha=sha(BASE); extractor_sha=sha(extractor)
    # Train and select architecture using development data only; do not extract
    # heldout features until all weights and selection have been frozen.
    captures={}; request_hashes={}
    for k in ('nli_train','nli_dev','retrieval_train','retrieval_dev'):
        captures[k],request_hashes[k]=capture(rows[k],extractor); print('captured',k,len(rows[k]),flush=True)
    relations=fit_relations(captures['nli_train'],captures['nli_dev'],rows['nli_train'],rows['nli_dev'],steps)
    retrieval=fit_retrieval(captures['retrieval_train'],captures['retrieval_dev'],rows['retrieval_train'],rows['retrieval_dev'],steps)
    weights_manifest={}
    for task,models in [('relation',relations),('retrieval',retrieval)]:
        for kind,seed,model,mu,scale,temp,metric in models:
            name=f'{task}-{kind}-{seed}'; path=out/(name+'.json')
            payload=dict(task=task,architecture=kind,seed=seed,base_sha256=base_sha,extractor_sha256=extractor_sha,manifest_sha256=expected,
                         normalization=dict(mean=mu.tolist(),scale=scale.tolist()),temperature=temp,dev=metric,
                         weights={k:v.tolist() for k,v in model.state_dict().items()})
            with path.open('xb') as f:f.write(json_bytes(payload)+b'\n')
            weights_manifest[name]=sha(path)
    selected={task:f'{task}-{best[0]}-{best[1]}' for task,models in [('relation',relations),('retrieval',retrieval)] for best in [max(models,key=lambda t:(t[-1]['accuracy'],-t[-1]['nll']))]}
    (out/'frozen-heads.json').write_bytes(json_bytes(dict(heads=weights_manifest,selected=selected,selection='internal development accuracy then NLL only'))+b'\n')
    old={}; old_hashes={}
    for seed in SEEDS:
        p=ROOT/f'target/round42/record-criterion-seed{seed}.json'; h=json.loads(p.read_bytes())
        if h['base_model_sha256']!=base_sha or h['feature_dim']!=FEATURE_DIM: raise ValueError('Old head incompatible')
        old[str(seed)]=h;old_hashes[str(seed)]=sha(p)
    raw=BASE.read_bytes(); n=int.from_bytes(raw[14:18],'little')&0x7fffffff; spec=json.loads(raw[18:18+n])['v95']['score_head']
    lw=torch.tensor(spec['pair_weights'],dtype=torch.float32); lt=max(spec['pair_temp'],.1)
    results={}; observations={}
    for k in ('inferbr_test','hans_test','retrieval_test'):
        feats,request_hashes[k]=capture(rows[k],extractor); wrapped,request_hashes[k+'_legacy']=capture(rows[k],extractor,wrapped=True)
        is_retrieval=k=='retrieval_test'; binary=k=='hans_test'
        y=torch.tensor([r['target' if is_retrieval else 'gold'] for r in rows[k]])
        x=torch.stack([v[:,0] if is_retrieval else v[0,0] for v in feats]); base=x[...,1]+x[...,2] if is_retrieval else base_logits(x)
        baseline=base.softmax(1); variants={'base_direct':baseline}
        for kind,seed,model,mu,scale,temp,_ in retrieval if is_retrieval else relations:
            with torch.no_grad(): variants[f'{kind}-{seed}']=(model(((x-mu)/scale).clamp(-8,8),base)/temp).softmax(1)
        old_out=old_predictions(wrapped,old,lw,lt)
        for seed,(p,r) in old_out.items(): variants['round42-'+seed]=r if is_retrieval else p
        results[k]={name:dict(metrics=direct_metrics(p,y,binary),paired=transitions(baseline,p,y,binary)) for name,p in variants.items()}
        observations[k]=[dict(id=r['id'],gold=int(y[i]),probabilities={name:p[i].tolist() for name,p in variants.items()}) for i,r in enumerate(rows[k])]
        print(k,json.dumps(results[k]),flush=True)
    if sha(BASE)!=base_sha or sha(extractor)!=extractor_sha or sha(out/'manifest.json')!=expected: raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,model_sha256=base_sha,extractor_sha256=extractor_sha,
                manifest_sha256=expected,trainer_sha256=sha(Path(__file__)),steps_per_seed=steps,old_head_sha256=old_hashes,
                frozen_heads_sha256=sha(out/'frozen-heads.json'),selected_before_test=selected,request_hashes=request_hashes,results=results,observations=observations)
    with (out/'results.json').open('xb') as f:f.write(json_bytes(report)+b'\n')
    print('report_sha256',sha(out/'results.json'),flush=True)


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--output',type=Path,required=True);p.add_argument('--freeze-only',action='store_true')
    p.add_argument('--extractor',type=Path);p.add_argument('--expected-manifest-sha256');p.add_argument('--steps',type=int,default=300)
    a=p.parse_args();out=a.output.resolve()
    if not out.is_relative_to(ROOT/'target'):p.error('Local target outputs only')
    if a.freeze_only:freeze(out)
    else:
        if not a.extractor or not a.expected_manifest_sha256 or not 50<=a.steps<=1000:p.error('Require pinned inventory, extractor and bounded steps')
        run(out,a.extractor.resolve(),a.expected_manifest_sha256,a.steps)
