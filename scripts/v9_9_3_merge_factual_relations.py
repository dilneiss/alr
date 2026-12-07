#!/usr/bin/env python3
"""C33: select a quantized weight-space merge on training data only.

The two relation branches descend from the same frozen encoder. Interpolate
their dequantized weights and requantize each proposed merge. Select the best
training accuracy subject to retaining at least 99% of originally correct
training predictions. Holdout and registered evaluation are read only after
the merge coefficient is fixed. No runtime router or calibration changes.
"""
import argparse
import copy
import hashlib
import json
import struct
from pathlib import Path

import numpy as np
import torch

import v9_6_train_pytorch as v96
import v9_8_calibrate_and_train as v98
from v9_9_3_build_factual_specialist import decode, compose
from v9_9_3_build_mixed_relations import key
from v9_9_3_relation_training_data import fingerprint

GRID = (0., .125, .25, .375, .5, .625, .75, .875, 1.)
MODULES = (('noul_xa_proj','xa_proj','xa_bias'),('noul_esim_lin','esim_w','esim_b'),('noul_cross_hidden_lin','cross_hidden_w','cross_hidden_b'))


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def select_trial(trials):
    eligible=[r for r in trials if r['original_correct_retention']>=.99]
    if not eligible:raise ValueError('No retained reference')
    return max(eligible,key=lambda r:(r['correct'],-r['alpha']))


def merge_specs(base,donor,alpha):
    if alpha not in GRID:raise ValueError('Unregistered merge coefficient')
    out=copy.deepcopy(base);v=out['v95'];b=base['v95'];d=donor['v95'];cross=v['v96']['noul_cross'];bc=b['v96']['noul_cross'];dc=d['v96']['noul_cross']
    def mix(a,z):
        a,z=np.asarray(a,dtype=np.float32),np.asarray(z,dtype=np.float32)
        if a.shape!=z.shape:raise ValueError('Shape mismatch')
        return (1-alpha)*a+alpha*z
    if alpha==0:return out
    if alpha==1:
        v['v96']['noul_cross']=copy.deepcopy(dc);v['w_nli']=copy.deepcopy(d['w_nli']);v['b_nli']=copy.deepcopy(d['b_nli']);return out
    for _,w,bias in MODULES:
        cross[w]=v96.qmat_dict(mix(v98._dequant_qmat(bc[w]),v98._dequant_qmat(dc[w])))
        cross[bias]=mix(bc[bias],dc[bias]).tolist()
    for k in ('w_nli','b_nli'):v[k]=mix(b[k],d[k]).tolist()
    return out


def encode(spec,payload):
    metadata=json.dumps(spec,ensure_ascii=False,separators=(',',':')).encode('utf8');body=struct.pack('<I',len(metadata))+metadata+payload
    raw=b'ALRSR1\0\0'+struct.pack('<HI',1,len(body))+body
    return raw+hashlib.sha256(raw).digest()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('base','donor','corpus','out','audit'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.out.exists() or a.audit.exists():raise ValueError('Refusing overwrite')
    raws={k:getattr(a,k).read_bytes() for k in ('base','donor','corpus')};base,payload=decode(raws['base']);donor,_=decode(raws['donor']);compose(raws['base'],raws['donor'])
    c=json.loads(raws['corpus']);train,held=c['train'],c['holdout']
    if c.get('development_only') is not True or c.get('formal_qualification') is not False or any(fingerprint(c[s])!=c[s+'_sha256'] for s in ('train','holdout')):raise ValueError('Corpus binding failed')
    if {key(r[k]) for r in train for k in ('state','proposition')} & {key(r[k]) for r in held for k in ('state','proposition')}:raise ValueError('Text overlap')
    device=torch.device('cuda');torch.manual_seed(104);torch.set_num_threads(4)
    if not torch.cuda.is_available():raise RuntimeError('CUDA unavailable')
    cache=Path(__file__).resolve().parents[1]/'data/cache';tok=v96.UnigramViterbiFast(cache/'v9_5_sp_vocab_24576.json')
    net,_,_=v98.load_alrsr1_into_net(a.base,np.load(cache/'v9_5_e5_subword_init.npz')['emb_24576'].astype(np.float32),device);net.eval()
    @torch.no_grad()
    def prepare(rows):
        texts=list(dict.fromkeys(r[k] for r in rows for k in ('state','proposition')));lookup={s:i for i,s in enumerate(texts)};enc=[tok.encode_wrapped(s) for s in texts]
        x,_,_,mask=v98.precompute_stage1_cache(net,torch.tensor([e[0] for e in enc],device=device),torch.tensor([e[1] for e in enc]),batch_size=128)
        pairs=torch.tensor([[lookup[r['state']],lookup[r['proposition']]] for r in rows],device=device)
        return x,mask,pairs,torch.tensor([r['label'] for r in rows],device=device)
    @torch.no_grad()
    def load_branch(spec):
        v=spec['v95'];cross=v['v96']['noul_cross']
        for name,w,b in MODULES:
            mod=getattr(net,name);mod.weight.copy_(torch.from_numpy(v98._dequant_qmat(cross[w])).to(device));mod.bias.copy_(torch.tensor(cross[b],device=device))
        net.head_nli.weight.copy_(torch.tensor(v['w_nli'],device=device));net.head_nli.bias.copy_(torch.tensor(v['b_nli'],device=device))
    @torch.no_grad()
    def predict(data,spec):
        load_branch(spec);x,mask,pairs,_=data;result=[]
        for batch in pairs.split(96):
            i,j=batch.T;ax=net.noul_xa_proj(x[i].float())*mask[i].float().unsqueeze(-1);bx=net.noul_xa_proj(x[j].float())*mask[j].float().unsqueeze(-1)
            _,_,nli,_=net.cross_attend_batch(ax,mask[i],bx,mask[j],use_noul_branch=True);result.append(nli.argmax(-1))
        return torch.cat(result)
    def stats(pred,gold,original):
        correct=pred==gold;prior=original==gold;lost=int((prior&~correct).sum());recovered=int((~prior&correct).sum());n=int(prior.sum())
        if n==0:raise ValueError('Empty originally correct inventory')
        return dict(count=len(gold),correct=int(correct.sum()),original_correct=n,original_correct_retention=1-lost/n,regressed=lost,recovered=recovered,by_label={str(k):{'count':int((gold==k).sum()),'correct':int(((gold==k)&correct).sum())} for k in range(3)})
    data=prepare(train);original=predict(data,base);trials=[]
    for alpha in GRID:
        pred=predict(data,merge_specs(base,donor,alpha));trial=dict(alpha=alpha,**stats(pred,data[-1],original));trials.append(trial);print('training',trial,flush=True)
    selected=select_trial(trials);alpha=selected['alpha'];chosen=merge_specs(base,donor,alpha);chosen['v95']['model_tag']='v99_3_retention_weight_merge';chosen['provenance']['trained_on']='v9_9_3_training_only_weight_merge'
    artifact=compose(raws['base'],encode(chosen,payload))
    # Freeze selection and bytes before evaluating the reserved split.
    with a.out.open('xb') as f:f.write(artifact)
    del data,original;torch.cuda.empty_cache();data=prepare(held);original=predict(data,base);holdout={str(x):stats(predict(data,spec),data[-1],original) for x,spec in [('base',base),('donor',donor),('selected',chosen)]}
    if any(sha(getattr(a,k).read_bytes())!=sha(v) for k,v in raws.items()):raise ValueError('Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256={k:sha(v) for k,v in raws.items()},trainer_sha256=sha(Path(__file__).read_bytes()),artifact=a.out.as_posix(),artifact_sha256=sha(artifact),grid=GRID,retention_floor=.99,selected_alpha=alpha,training_trials=trials,selected_training=selected,holdout=holdout,limitations=['Training-only grid selection; heldout metrics never select a coefficient.','Retention floor is an experimental constraint on training predictions, not a replacement for G12 or any gate.','Quantized weight-space merge assumes shared initialization; PyTorch predictions may differ from Rust.','Mixed annotated and synthetic supervision is not independent qualification. No calibration or routing changes.'])
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('selected',alpha,'holdout',holdout,'candidate',report['artifact_sha256'],flush=True)


if __name__=='__main__':main()
