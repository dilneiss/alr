"""Train-only contextual teacher adaptation screen; no student distillation.

The local, pinned INT8 E5 model runs offline on CPU. The adapted teacher is
screened before any decision to distill. No protected validation is loaded.
"""
from __future__ import annotations

import argparse
import json
import os
from pathlib import Path

import numpy as np
import onnxruntime as ort
import tokenizers
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_build_evidence import ROOT, sha, source_snapshot
from v9_9_3_contrastive_surfaces_c131 import inventory, read, write, require, DOMAINS

MODEL = ROOT/'models/semantic/e5-small-int8'
REVISION = '614241f622f53c4eeff9890bdc4f31cfecc418b3'
MODEL_SHA = '8da4c9ba0ad59f58e8566839425d7fd6339d31414d0ce5cba2d7d0afb75dd8b6'
TOKENIZER_SHA = '0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39'
DIM = 384
SEED = 104
PER_CLASS = 8
STEPS = 160
TEACHER_MIN_TOP1 = .90


def verify_manifest(directory):
    manifest = read(directory/'manifest.json')
    require(manifest['repo']=='intfloat/multilingual-e5-small' and manifest['revision']==REVISION and manifest['license']=='mit' and manifest['slug']=='e5-small-int8','unexpected teacher identity')
    files = {f['path']:f for f in manifest['files']}
    require(len(files)==len(manifest['files'])==5 and set(files)=={'model.onnx','tokenizer.json','config.json','tokenizer_config.json','special_tokens_map.json'},'invalid model file inventory')
    require(files['model.onnx']['sha256']==MODEL_SHA and files['tokenizer.json']['sha256']==TOKENIZER_SHA,'unexpected weight/tokenizer pin')
    pins={directory/'manifest.json':sha(directory/'manifest.json')}
    for name,record in files.items():
        p=directory/name
        require(p.stat().st_size==record['bytes'] and sha(p)==record['sha256'],'teacher file mismatch: '+name)
        pins[p]=record['sha256']
    return pins


class Teacher:
    def __init__(self, directory):
        self.tok=tokenizers.Tokenizer.from_file(str(directory/'tokenizer.json'))
        self.tok.enable_truncation(max_length=128)
        self.tok.enable_padding(pad_id=1,pad_token='<pad>')
        options=ort.SessionOptions();options.intra_op_num_threads=min(8,max(1,(os.cpu_count() or 2)//2));options.inter_op_num_threads=1
        self.session=ort.InferenceSession(str(directory/'model.onnx'),sess_options=options,providers=['CPUExecutionProvider'])
        self.inputs={i.name for i in self.session.get_inputs()}

    def embed(self,texts,prefix):
        result=[]
        for start in range(0,len(texts),32):
            enc=self.tok.encode_batch([prefix+t for t in texts[start:start+32]])
            ids=np.array([e.ids for e in enc],dtype=np.int64);mask=np.array([e.attention_mask for e in enc],dtype=np.int64)
            feeds=dict(input_ids=ids,attention_mask=mask)
            if 'token_type_ids' in self.inputs:feeds['token_type_ids']=np.zeros_like(ids)
            hidden=self.session.run(None,feeds)[0]
            require(hidden.shape==(*ids.shape,DIM) and np.isfinite(hidden).all(),'invalid contextual output')
            pooled=(hidden*mask[...,None]).sum(1)/np.maximum(mask.sum(1,keepdims=True),1)
            result.append(F.normalize(torch.from_numpy(pooled.astype(np.float32)),dim=-1))
        return torch.cat(result)


class Adapter(nn.Module):
    def __init__(self):
        super().__init__();self.delta=nn.Linear(DIM,DIM,bias=False);nn.init.zeros_(self.delta.weight)

    def forward(self,x):return F.normalize(x+self.delta(x),dim=-1)


def fit(q,p,a,gold,domain):
    torch.manual_seed(SEED);torch.set_num_threads(4);torch.use_deterministic_algorithms(True)
    model=Adapter();opt=torch.optim.AdamW(model.parameters(),lr=.001,weight_decay=.01);rng=torch.Generator().manual_seed(SEED)
    losses=[]
    for _ in range(STEPS):
        ix=torch.randperm(len(q),generator=rng)[:128];g=gold[ix];mask=domain[g,None]==domain[None,:]
        x,y,z=model(q[ix]),model(p),model(a)
        primary=(x@y.T/.07).masked_fill(~mask,-torch.inf);para=(x@z.T/.07).masked_fill(~mask,-torch.inf)
        loss=(F.cross_entropy(primary,g)+F.cross_entropy(para,g))/2 + .2*(1-(y*z).sum(-1)).mean() + .2*(1-(x*q[ix]).sum(-1)).mean()
        require(bool(torch.isfinite(loss)),'nonfinite loss');opt.zero_grad();loss.backward();opt.step();losses.append(float(loss.detach()))
    return model.eval(),losses


def screen(metrics):
    rows=list(metrics.values());require(len(rows)==4,'missing calibration view')
    deltas=[(r['adapted_correct']-r['frozen_correct'])/r['total'] for r in rows]
    minimum=min(r['adapted_correct']/r['total'] for r in rows)
    return dict(worst_delta=min(deltas),macro_delta=sum(deltas)/len(deltas),minimum_adapted_top1=minimum,teacher_eligible=minimum>=TEACHER_MIN_TOP1 and min(deltas)>=0)


@torch.no_grad()
def evaluate(teacher,adapter,cal,baseline):
    metrics={}
    for d,(labels,rows,desc) in cal.items():
        rows=[r for r in rows if not r['is_oos']];q=teacher.embed([r['text'] for r in rows],'query: ');g=torch.tensor([labels.index(r['label']) for r in rows])
        for surface in ('primary','paraphrase'):
            c=teacher.embed([desc[l][surface] for l in labels],'passage: ')
            raw=(q@c.T).argmax(1)==g;adapted=(adapter(q)@adapter(c).T).argmax(1)==g
            metrics[d+':'+surface]=dict(total=len(rows),frozen_correct=sum(baseline[f'cal:{d}:{r["id"]}:{surface}'] for r in rows),teacher_correct=int(raw.sum()),adapted_correct=int(adapted.sum()))
        print('calibration complete:',d,flush=True)
    return metrics


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--work',type=Path,required=True);p.add_argument('--out',type=Path,required=True);args=p.parse_args()
    require(not args.work.exists() and not args.out.exists(),'output exists')
    snapshot=source_snapshot();pins=verify_manifest(MODEL);train,desc,cal,baseline,data_pins=inventory();pins.update(data_pins)
    args.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(seed=SEED,per_class=PER_CLASS,steps=STEPS,teacher_min_top1=TEACHER_MIN_TOP1,teacher_revision=REVISION,teacher_sha256=MODEL_SHA,script_sha256=sha(Path(__file__)),max_tokens=128,provider='CPUExecutionProvider')
    write(args.work/'protocol.json',protocol)
    classes=sorted(desc);index={c:i for i,c in enumerate(classes)};counts={c:0 for c in classes};chosen=[]
    for d,l,t in train:
        if counts[d,l]<PER_CLASS:chosen.append((d,l,t));counts[d,l]+=1
    require(all(n==PER_CLASS for n in counts.values()),'incomplete training classes')
    teacher=Teacher(MODEL);print('embedding',len(chosen),'train queries',flush=True)
    q=teacher.embed([t for _,_,t in chosen],'query: ');a=teacher.embed([desc[c][1] for c in classes],'passage: ');b=teacher.embed([desc[c][0] for c in classes],'passage: ')
    gold=torch.tensor([index[d,l] for d,l,_ in chosen]);domain=torch.tensor([DOMAINS.index(d) for d,l in classes]);adapter,loss=fit(q,b,a,gold,domain)
    weights=args.work/'adapter.npz';np.savez(weights,delta=adapter.delta.weight.detach().numpy());lock=dict(weights_sha256=sha(weights),protocol_sha256=sha(args.work/'protocol.json'));write(args.work/'selection-lock.json',lock)
    print('adaptation locked; running calibration',flush=True);metrics=evaluate(teacher,adapter,cal,baseline);decision=screen(metrics)
    require(sha(weights)==lock['weights_sha256'] and sha(args.work/'protocol.json')==lock['protocol_sha256'] and source_snapshot()==snapshot and all(sha(path)==h for path,h in pins.items()),'input drift')
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=snapshot,protocol=protocol,lock=lock,training_queries=len(chosen),training_classes=len(classes),loss_first=loss[0],loss_last=loss[-1],inputs={path.relative_to(ROOT).as_posix():h for path,h in pins.items()},metrics=metrics,screen=decision,limitations=['Offline contextual teacher adaptation only; not distillation or a deployable student.','Calibration rank-only screen; OOS, acceptance and independent evaluation not performed.','License/revision checked against local manifest, not a new independent upstream audit.'])
    write(args.out,report);print(json.dumps(dict(metrics=metrics,screen=decision)))


if __name__=='__main__':main()
