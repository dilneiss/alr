#!/usr/bin/env python3
"""Learn a directional token-alignment representation; keep native model frozen.

External heldouts are never featurized until architecture/weights are frozen.
This is research only; do not activate a head on the basis of this proxy.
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

from v9_9_3_relation_round43 import BASE, ROOT, SEEDS, checked, json_bytes, read_jsonl, sha, direct_metrics, transitions

DIM, LIMIT = 128, 64
torch.set_num_threads(4)


def capture(rows, exe, output):
    """Persist native token vectors, exact ordered pair digest, and truncation."""
    n=len(rows)
    a=np.zeros((n,LIMIT,DIM),np.float16); b=np.zeros_like(a)
    lengths=np.zeros((n,2),np.int16); base=np.zeros((n,3),np.float32)
    truncated=np.zeros(n,np.bool_); hashes=[]
    for start in range(0,n,96):
        part=rows[start:start+96]
        requests=[dict(premise=r['records'][0],claim=r['claim']) for r in part]
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/'requests.json'; p.write_bytes(json_bytes(requests)); h=sha(p)
            result=json.loads(subprocess.check_output([str(exe),str(BASE),str(p)],timeout=180))
        if result['artifact_sha256']!=sha(BASE) or result['input_sha256']!=h or result['token_dim']!=DIM or len(result['rows'])!=len(part):
            raise ValueError('Capture identity mismatch')
        for i,r in enumerate(result['rows'],start):
            for j,(key,arr) in enumerate((('premise',a),('claim',b))):
                v=np.array(r[key],dtype=np.float32)
                if v.ndim!=2 or v.shape[1]!=DIM or not 2<=len(v)<=LIMIT or not np.isfinite(v).all() or abs(v).max()>65504:
                    raise ValueError('Invalid native vector')
                arr[i,:len(v)]=v; lengths[i,j]=len(v)
            base[i]=r['base'][::-1]; truncated[i]=r['truncated']
        hashes.append(h)
        if start%960==0: print('capture',output.name,start,n,flush=True)
    if not np.isfinite(base).all() or not np.allclose(base.sum(1),1,atol=1e-5): raise ValueError('Native probabilities invalid')
    with output.open('xb') as f: np.savez(f,a=a,b=b,lengths=lengths,base=base,truncated=truncated)
    return dict(sha256=sha(output),requests=hashes,rows=n,truncated=int(truncated.sum()))


class Pairs:
    def __init__(self, path, rows):
        with np.load(path,allow_pickle=False) as z:
            self.a=torch.from_numpy(z['a']); self.b=torch.from_numpy(z['b']); self.lengths=torch.from_numpy(z['lengths']); self.base=torch.from_numpy(z['base']).clamp_min(1e-8).log(); self.truncated=torch.from_numpy(z['truncated'])
        self.y=torch.tensor([r['gold'] for r in rows]); self.rows=rows

    def batch(self, ix):
        lengths=self.lengths[ix]; size=int(lengths.max()); masks=torch.arange(size)[None,None,:]<lengths[:,:,None]
        return self.a[ix,:size].float(),self.b[ix,:size].float(),masks[:,0],masks[:,1],self.base[ix],self.y[ix]


class TokenAlignment(nn.Module):
    """Learn token coordinates, cross alignment and ordered composition.

    Each directional relation is represented by projected token, aligned token,
    signed difference, and product. The convolutional variant additionally
    composes adjacent token relations before masked mean/max pooling.
    """
    def __init__(self, kind):
        super().__init__(); self.kind=kind
        self.project=nn.Sequential(nn.LayerNorm(DIM),nn.Linear(DIM,32),nn.Tanh())
        self.query=nn.Linear(32,24,bias=False); self.key=nn.Linear(32,24,bias=False)
        self.compare=nn.Sequential(nn.Linear(128,48),nn.GELU())
        self.compose=nn.Conv1d(48,48,3,padding=1) if kind=='ordered' else None
        self.head=nn.Sequential(nn.Linear(192,64),nn.GELU(),nn.Dropout(.1),nn.Linear(64,3))
        nn.init.zeros_(self.head[-1].weight); nn.init.zeros_(self.head[-1].bias)

    def directional(self,a,b,ma,mb):
        sim=self.query(a)@self.key(b).transpose(1,2)/24**.5
        align=sim.masked_fill(~mb[:,None,:],-1e4).softmax(-1)@b
        x=self.compare(torch.cat([a,align,a-align,a*align],-1))*ma[:,:,None]
        if self.compose is not None: x=(x+F.gelu(self.compose(x.transpose(1,2)).transpose(1,2)))*ma[:,:,None]
        mean=x.sum(1)/ma.sum(1,keepdim=True).clamp_min(1)
        peak=x.masked_fill(~ma[:,:,None],-1e4).max(1).values
        return torch.cat([mean,peak],-1)

    def forward(self,a,b,ma,mb,base):
        a,b=self.project(a),self.project(b)
        latent=torch.cat([self.directional(a,b,ma,mb),self.directional(b,a,mb,ma)],-1)
        return base+4*torch.tanh(self.head(latent))


@torch.no_grad()
def predict(model,data):
    model.eval(); return torch.cat([model(*data.batch(slice(i,i+64))[:-1]) for i in range(0,len(data.y),64)])


def train(train_data,dev,steps,kind,seed):
    torch.manual_seed(seed); rng=np.random.default_rng(seed)
    model=TokenAlignment(kind); opt=torch.optim.AdamW(model.parameters(),lr=.0015,weight_decay=.02)
    strata=collections.defaultdict(list)
    for i,row in enumerate(train_data.rows): strata[(row['language'],row['gold'])].append(i)
    for step in range(steps):
        model.train(); ix=torch.tensor([i for group in strata.values() for i in rng.choice(group,8,replace=len(group)<8)])
        a,b,ma,mb,base,y=train_data.batch(ix); z=model(a,b,ma,mb,base)
        correct=base.argmax(1)==y
        loss=F.cross_entropy(z,y)+.02*(z-base).square().mean()
        # Explicit hard retention margin on originally correct training pairs,
        # rather than KL alone. Negative examples and reversed relation order
        # retain distinct token representations.
        if correct.any():
            zz=z[correct]; yy=y[correct]; gold=zz.gather(1,yy[:,None]).squeeze(1)
            rival=zz.masked_fill(F.one_hot(yy,3).bool(),-1e4).max(1).values
            loss=loss+2*F.relu(.25-gold+rival).mean()+F.kl_div(zz.log_softmax(1),base[correct].softmax(1),reduction='batchmean')
        opt.zero_grad(); loss.backward(); torch.nn.utils.clip_grad_norm_(model.parameters(),1.); opt.step()
    logits=predict(model,dev); temp=min((.5+i*.05 for i in range(51)),key=lambda t:float(F.cross_entropy(logits/t,dev.y)))
    p=(logits/temp).softmax(1); metrics=direct_metrics(p,dev.y); paired=transitions(dev.base.softmax(1),p,dev.y)
    print('trained',kind,seed,metrics['accuracy'],paired,flush=True)
    return model,temp,metrics,paired


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--extractor',type=Path,required=True);p.add_argument('--steps',type=int,default=400);p.add_argument('--external-sha256',required=True);a=p.parse_args()
    if not 100<=a.steps<=1000:p.error('Bounded steps 100–1000')
    exe=a.extractor.resolve(); root=ROOT/'target/round44'; prior=ROOT/'target/round43'; external=root/'external'
    manifest=json.loads(checked(external/'manifest.json',a.external_sha256).read_bytes())
    pin=manifest['prior_manifest_sha256']; old=json.loads(checked(prior/'manifest.json',pin).read_bytes())
    out=root/'token_alignment';out.mkdir(exist_ok=False)
    base_sha=sha(BASE);exe_sha=sha(exe); captures={}; datasets={}
    for name in ('nli_train','nli_dev'):
        rows=read_jsonl(checked(prior/(name+'.jsonl'),old['artifacts'][name]['sha256']))
        path=out/(name+'.npz');captures[name]=capture(rows,exe,path);datasets[name]=Pairs(path,rows)
    heads={}; models={}
    for kind in ('alignment','ordered'):
        for seed in SEEDS:
            model,temp,metrics,paired=train(datasets['nli_train'],datasets['nli_dev'],a.steps,kind,seed)
            name=f'{kind}-{seed}'; path=out/(name+'.json');payload=dict(architecture=kind,seed=seed,temperature=temp,dev=metrics,paired=paired,weights={k:v.tolist() for k,v in model.state_dict().items()})
            path.write_bytes(json_bytes(payload)+b'\n');heads[name]=dict(sha256=sha(path),dev=metrics,paired=paired);models[name]=(model,temp)
    selected=max(heads,key=lambda k:(heads[k]['dev']['correct'],-heads[k]['paired']['regressed'],-heads[k]['dev']['nll']))
    frozen=dict(heads=heads,selected=selected,selection='internal dev correct, then lower regression count, then NLL',steps=a.steps,model_sha256=base_sha,extractor_sha256=exe_sha,trainer_sha256=sha(Path(__file__)),prior_manifest_sha256=pin,external_manifest_sha256=a.external_sha256,captures=captures.copy())
    (out/'frozen-heads.json').write_bytes(json_bytes(frozen)+b'\n')
    print('frozen',selected,sha(out/'frozen-heads.json'),flush=True)
    del datasets
    results={}; observations={}
    for name,info in manifest['sources'].items():
        rows=read_jsonl(checked(external/(name+'.jsonl'),info['sha256'])); path=out/(name+'.npz');captures[name]=capture(rows,exe,path);data=Pairs(path,rows)
        base=data.base.softmax(1);binary=bool(rows[0]['binary']);variants={'base':base}
        for head,(model,temp) in models.items(): variants[head]=(predict(model,data)/temp).softmax(1)
        results[name]={k:dict(metrics=direct_metrics(v,data.y,binary),paired=transitions(base,v,data.y,binary)) for k,v in variants.items()}
        observations[name]=[dict(id=r['id'],gold=r['gold'],truncated=bool(data.truncated[i]),probabilities={k:v[i].tolist() for k,v in variants.items()}) for i,r in enumerate(rows)]
        print(name,{k:(v['metrics']['correct'],v['paired']['regressed']) for k,v in results[name].items()},flush=True)
        del data
    checked(BASE,base_sha);checked(exe,exe_sha);checked(external/'manifest.json',a.external_sha256)
    report=dict(development_only=True,promotion_eligible=False,selected_before_test=selected,frozen_heads_sha256=sha(out/'frozen-heads.json'),captures=captures,results=results,observations=observations)
    (out/'results.json').write_bytes(json_bytes(report)+b'\n');print('report_sha256',sha(out/'results.json'),flush=True)


if __name__=='__main__':main()
