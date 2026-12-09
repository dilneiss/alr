#!/usr/bin/env python3
"""Contrastive hierarchical document retrieval on independent gold spans.

Do not promote an experimental projection from retrieval accuracy alone.
All architecture selection and fitting use only train/internal development.
The external partitions are captured only after weights have been frozen.
"""
from __future__ import annotations
import argparse
import collections
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F
from v9_9_3_relation_round43 import BASE, ROOT, SEEDS, checked, json_bytes, read_jsonl, sha

torch.set_num_threads(4)
DIM=384

def capture(rows,exe,out):
    observations=[];model_sha=sha(BASE);exe_sha=sha(exe);request_hashes=[]
    for i in range(0,len(rows),32):
        part=rows[i:i+32];payload=[dict(document=r['document'],claim=r['claim']) for r in part]
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/'pairs.json';p.write_bytes(json_bytes(payload));h=sha(p)
            data=json.loads(subprocess.check_output([str(exe),str(BASE),str(p)],timeout=180))
        if data['model_sha256']!=model_sha or data['inventory_sha256']!=h or len(data['rows'])!=len(part):raise ValueError('Capture identity mismatch')
        for r,obs in zip(part,data['rows'],strict=True):
            doc=r['document'].encode();windows=obs['windows']
            if any(not 0<=w['start']<w['end']<=len(doc) for w in windows):raise ValueError('Invalid window offsets')
            for w in windows:doc[w['start']:w['end']].decode()
            obs['id']=r['id'];observations.append(obs)
        request_hashes.append(h)
    checked(exe,exe_sha);checked(BASE,model_sha)
    with out.open('xb') as f:
        for row in observations:f.write(json_bytes(row)+b'\n')
    return observations,dict(sha256=sha(out),rows=len(rows),requests=request_hashes)

class Batch:
    def __init__(self,rows,observations):
        assert len(rows)==len(observations) and all(r['id']==o['id'] for r,o in zip(rows,observations,strict=True))
        self.rows=rows;self.obs=observations
        size=max(1,max(len(o['windows']) for o in observations));n=len(rows)
        self.q=torch.tensor([o['claim_vector'] for o in observations],dtype=torch.float32)
        self.w=torch.zeros((n,size,self.q.shape[-1]));self.base=torch.zeros((n,size));self.mask=torch.zeros((n,size),dtype=torch.bool);self.gold=torch.zeros_like(self.mask)
        self.eligible=torch.tensor([o['complete'] and not o['claim_truncated'] for o in observations])
        for i,(r,o) in enumerate(zip(rows,observations,strict=True)):
            for j,w in enumerate(o['windows']):
                self.w[i,j]=torch.tensor(w['vector']);self.base[i,j]=.5*w['base'][0]+.5*w['base'][2];self.mask[i,j]=True
                self.gold[i,j]=any(w['start']<=start and w['end']>=end for start,end in r['spans'])
        self.usable=self.eligible & self.gold.any(1) & (self.mask & ~self.gold).any(1)
        assert torch.isfinite(self.w).all() and torch.isfinite(self.q).all() and torch.isfinite(self.base).all()

    def batch(self,indices):return self.q[indices],self.w[indices],self.base[indices],self.mask[indices],self.gold[indices]

class Retriever(nn.Module):
    def __init__(self,kind,dim):
        super().__init__();self.kind=kind
        self.query=nn.Linear(dim,48,bias=False);self.evidence=nn.Linear(dim,48,bias=False)
        self.cross=nn.Sequential(nn.Linear(48*4,64),nn.GELU(),nn.Linear(64,1)) if kind=='cross' else None
        if self.cross is not None:nn.init.zeros_(self.cross[-1].weight);nn.init.zeros_(self.cross[-1].bias)
        self.scale=nn.Parameter(torch.tensor(0.))

    def forward(self,q,w,base,mask):
        a=F.normalize(self.query(q),dim=-1)[:,None,:].expand(-1,w.shape[1],-1);b=F.normalize(self.evidence(w),dim=-1)
        residual=(a*b).sum(-1)*torch.tanh(self.scale)
        if self.cross is not None:residual=residual+torch.tanh(self.cross(torch.cat([a,b,a-b,a*b],-1)).squeeze(-1))
        return (base+.3*torch.tanh(residual)).masked_fill(~mask,-1e4)

@torch.no_grad()
def scores(model,data):
    model.eval();return torch.cat([model(*data.batch(slice(i,i+32))[:-1]) for i in range(0,len(data.rows),32)])

def covered(windows,spans):
    merged=[]
    for start,end in sorted((w['start'],w['end']) for w in windows):
        if merged and merged[-1][1]>=start:merged[-1][1]=max(merged[-1][1],end)
        else:merged.append([start,end])
    return sum(any(a<=start and b>=end for a,b in merged) for start,end in spans)

def measure(data,z):
    ranked=z.masked_fill(~data.mask,-1e4).argsort(dim=1,descending=True,stable=True)
    result=[]
    for i,(r,o) in enumerate(zip(data.rows,data.obs,strict=True)):
        order=[int(j) for j in ranked[i] if data.mask[i,j]]
        hits=[covered([o['windows'][j] for j in order[:k]],r['spans']) for k in (1,3)]
        # Coverage is union of original source ranges, not semantic truth.
        result.append(dict(id=r['id'],rank=order,top1=bool(hits[0]),all_top3=hits[1]==len(r['spans']),spans_top3=hits[1],spans=len(r['spans']),complete=bool(data.eligible[i]),eligible=bool(data.usable[i]),window_count=len(order)))
    return result

def summary(rows,base):
    assert len(rows)==len(base) and all(a['id']==b['id'] for a,b in zip(rows,base,strict=True))
    out=dict(n=len(rows),complete=sum(r['complete'] for r in rows),contrastive_eligible=sum(r['eligible'] for r in rows))
    for key in ('top1','all_top3'):
        out[key]=sum(r[key] for r in rows);out[key+'_recovered']=sum(not b[key] and a[key] for a,b in zip(rows,base));out[key+'_regressed']=sum(b[key] and not a[key] for a,b in zip(rows,base))
    out['spans_top3']=sum(r['spans_top3'] for r in rows);out['spans']=sum(r['spans'] for r in rows)
    return out

def train(data,dev,kind,seed,steps):
    torch.manual_seed(seed);rng=np.random.default_rng(seed);model=Retriever(kind,data.q.shape[-1]);opt=torch.optim.AdamW(model.parameters(),lr=.002,weight_decay=.02)
    strata=collections.defaultdict(list)
    for i,r in enumerate(data.rows):
        if data.usable[i]:strata[r['language']].append(i)
    if set(strata)!={'en','pt-BR'}:raise ValueError('Insufficient bilingual contrastive examples')
    for _ in range(steps):
        ix=torch.tensor([i for ids in strata.values() for i in rng.choice(ids,16,replace=len(ids)<16)])
        q,w,base,mask,gold=data.batch(ix);model.train();z=model(q,w,base,mask);native=base.masked_fill(~mask,-1e4)
        # Multiple annotated positive windows; hard negatives compete in the
        # same document. Margin-retention is applied only to training pairs
        # the native retriever already ranks correctly.
        loss=(torch.logsumexp(z*15,dim=1)-torch.logsumexp((z*15).masked_fill(~gold,-1e4),dim=1)).mean()
        correct=gold.gather(1,native.argmax(1,keepdim=True)).squeeze(1)
        if correct.any():
            a=z[correct].masked_fill(~gold[correct],-1e4).max(1).values;b=z[correct].masked_fill(~(mask[correct]&~gold[correct]),-1e4).max(1).values
            loss=loss+8*F.relu(.02-a+b).mean()+.5*F.kl_div((z[correct]*15).log_softmax(1),(native[correct]*15).softmax(1),reduction='batchmean')
        loss=loss+.1*((z[mask]-base[mask]).square().mean());opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(model.parameters(),1.);opt.step()
    native=measure(dev,dev.base);result=measure(dev,scores(model,dev));metrics=summary(result,native)
    return model,metrics

def main():
    p=argparse.ArgumentParser();p.add_argument('--extractor',required=True,type=Path);p.add_argument('--expected',required=True);p.add_argument('--steps',type=int,default=300);args=p.parse_args();assert 50<=args.steps<=1000
    root=ROOT/'target/round45/document';manifest=json.loads(checked(root/'manifest.json',args.expected).read_bytes());out=ROOT/'target/round45/document-training';out.mkdir(exist_ok=False)
    exe=args.extractor.resolve();identities=dict(extractor_sha256=sha(exe),model_sha256=sha(BASE),trainer_sha256=sha(Path(__file__)),inventory_sha256=args.expected,steps=args.steps);captures={};datasets={}
    def load(name):
        rows=read_jsonl(checked(root/(name+'.jsonl'),manifest['artifacts'][name]['sha256']));obs,cap=capture(rows,exe,out/(name+'-capture.jsonl'));captures[name]=cap;return Batch(rows,obs)
    for name in ('train','dev'):datasets[name]=load(name)
    heads={};models={}
    for kind in ('projection','cross'):
        for seed in SEEDS:
            name=f'{kind}-{seed}';model,metrics=train(datasets['train'],datasets['dev'],kind,seed,args.steps);path=out/(name+'.json');path.write_bytes(json_bytes(dict(architecture=kind,seed=seed,weights={k:v.tolist() for k,v in model.state_dict().items()},dev=metrics))+b'\n');heads[name]=dict(sha256=sha(path),dev=metrics);models[name]=model;print(name,metrics,flush=True)
    selected=max(heads,key=lambda k:(-heads[k]['dev']['top1_regressed'],-heads[k]['dev']['all_top3_regressed'],heads[k]['dev']['top1'],heads[k]['dev']['all_top3']))
    frozen=dict(**identities,selected=selected,selection='internal dev: minimize top1 losses, then all-top3 losses, then maximize corresponding recovery',heads=heads,captures=captures.copy());(out/'frozen-heads.json').write_bytes(json_bytes(frozen)+b'\n');print('frozen',selected,sha(out/'frozen-heads.json'),flush=True)
    results={};observations={}
    for name in ('external_en','external_pt'):
        data=load(name);base=measure(data,data.base);obs={'native':base,**{k:measure(data,scores(m,data)) for k,m in models.items()}};results[name]={k:summary(v,base) for k,v in obs.items()};observations[name]=obs;print(name,results[name],flush=True)
    report=dict(**identities,frozen_sha256=sha(out/'frozen-heads.json'),selected_before_test=selected,captures=captures,results=results,observations=observations,development_only=True,promotion_eligible=False);(out/'results.json').write_bytes(json_bytes(report)+b'\n');print('result_sha256',sha(out/'results.json'),flush=True)

if __name__=='__main__':main()
