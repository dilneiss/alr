#!/usr/bin/env python3
"""C49: class-disjoint intent projection, with frozen-backbone geometry replay.

Only existing Banking77 and CLINC training pools are used. Holdout classes
are excluded from this fitting stage, not necessarily from original pretraining.
The production ranker and acceptance operating points are unchanged.
"""
import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

import v9_6_train_pytorch as v96
import v9_8_calibrate_and_train as v98
from v9_9_3_build_factual_specialist import decode
from v9_9_3_merge_factual_relations import encode
from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_build_mixed_relations import key

POOLS=('banking77_tr','clinc150_tr')
SEED=104


def sha(raw):return hashlib.sha256(raw).hexdigest()


def split_pools(bundle):
    result={}
    for name in POOLS:
        p=bundle['choice_pools'][name];cs=sorted(p['candidates'],key=lambda c:c['label']);labels=[c['label'] for c in cs]
        if len(set(labels))!=len(labels):raise ValueError('Duplicate label')
        ordered=sorted(labels,key=lambda l:sha((name+':'+l).encode()))
        held=set(ordered[:max(2,len(ordered)//5)])
        for split in ('train','holdout'):
            allowed=held if split=='holdout' else set(labels)-held
            candidates=[c for c in cs if c['label'] in allowed]
            queries=[q for q in p['queries'] if q['label'] in allowed]
            if {q['label'] for q in queries}!=allowed:raise ValueError('Missing intent supervision')
            result[name+':'+split]=dict(candidates=candidates,queries=queries)
    def texts(p):return {key(s) for s in [*(q['text'] for q in p['queries']),*(c[f] for c in p['candidates'] for f in ('primary','paraphrase'))]}
    held_text=set().union(*(texts(p) for n,p in result.items() if n.endswith(':holdout')))
    for n,p in result.items():
        if not n.endswith(':train'):continue
        if any(key(c[f]) in held_text for c in p['candidates'] for f in ('primary','paraphrase')):raise ValueError('Shared description across split')
        p['queries']=[q for q in p['queries'] if key(q['text']) not in held_text]
        if {q['label'] for q in p['queries']}!={c['label'] for c in p['candidates']}:raise ValueError('Class lost after text isolation')
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','out','audit'):p.add_argument('--'+n,type=Path,required=True)
    p.add_argument('--steps',type=int,default=600);a=p.parse_args()
    if a.steps<1 or a.out.exists() or a.audit.exists():raise ValueError('Invalid experiment or existing output')
    raw={n:getattr(a,n).read_bytes() for n in ('base','bundle')};spec,payload=decode(raw['base']);v=spec['v95'];mean=v['v96']['sent_mean'];pools=split_pools(json.loads(raw['bundle']));rng=np.random.default_rng(SEED);torch.manual_seed(SEED);torch.set_num_threads(4)
    if not torch.cuda.is_available():raise RuntimeError('CUDA required for training')
    device=torch.device('cuda');cache=a.bundle.resolve().parent;vocab=cache/'v9_5_sp_vocab_24576.json';init=cache/'v9_5_e5_subword_init.npz';aux_hashes={str(f):sha(f.read_bytes()) for f in (vocab,init)}
    tok=v96.UnigramViterbiFast(vocab);net,_,_=v98.load_alrsr1_into_net(a.base,np.load(init)['emb_24576'].astype(np.float32),device);net.eval()
    texts=list(dict.fromkeys(s for p in pools.values() for s in [*(q['text'] for q in p['queries']),*(c[f] for c in p['candidates'] for f in ('primary','paraphrase'))]));lookup={s:i for i,s in enumerate(texts)}
    print('pools',[(n,len(p['queries']),len(p['candidates'])) for n,p in pools.items()],'texts',len(texts),flush=True)
    # Cache only the actual pooled representation, avoiding a corpus-sized
    # token-state allocation. Stage-1 is frozen; only sentence projection fits.
    pooled=[];original=[]
    with torch.no_grad():
        for start in range(0,len(texts),128):
            enc=[tok.encode_wrapped(s) for s in texts[start:start+128]]
            ids=torch.tensor([x[0] for x in enc],device=device);lens=torch.tensor([x[1] for x in enc]);x,sv,_,mask=v98.precompute_stage1_cache(net,ids,lens,batch_size=128);x=x.float()
            weights=net.attn_pool(x).squeeze(-1).masked_fill(~mask,-1e4).softmax(-1).unsqueeze(-1)
            pooled.append((weights*x).sum(1)+net.cls_mix*x[:,0,:]);original.append(sv)
    pooled=torch.cat(pooled);original=torch.cat(original);center=torch.tensor(mean,device=device);teacher=F.normalize(original-center,dim=-1)
    with torch.no_grad():
        parity=(F.normalize(net.sent_proj(pooled),dim=-1)-original).abs().max().item()
    if parity>.01:raise ValueError('Pooled cache parity failure')
    prepared={}
    for name,p in pools.items():
        labels=[c['label'] for c in p['candidates']];g=np.array([labels.index(q['label']) for q in p['queries']]);q=torch.tensor([lookup[x['text']] for x in p['queries']],device=device);cs=[torch.tensor([lookup[c[f]] for c in p['candidates']],device=device) for f in ('primary','paraphrase')];by_label=[np.flatnonzero(g==i) for i in range(len(labels))]
        prepared[name]=(q,torch.tensor(g,device=device),cs,by_label)
    for param in net.parameters():param.requires_grad_(False)
    for param in net.sent_proj.parameters():param.requires_grad_(True)
    def vectors(idx):return F.normalize(net.sent_proj(pooled[idx]),dim=-1)
    def rank(q,c):return F.normalize(vectors(q)-center,dim=-1)@F.normalize(vectors(c)-center,dim=-1).T
    @torch.no_grad()
    def measure():
        out={}
        for name,(q,g,cs,_) in prepared.items():
            counts=[]
            for c in cs:
                z=rank(q,c);counts.append(dict(correct=int((z.argmax(-1)==g).sum()),total=len(q),top14=int((z.topk(min(14,len(c)),dim=-1).indices==g[:,None]).any(-1).sum())))
            out[name]=counts
        return out
    before=measure();print('before',before,flush=True)
    opt=torch.optim.AdamW(net.sent_proj.parameters(),lr=2e-4,weight_decay=0.)
    for step in range(a.steps):
        name=POOLS[step%2]+':train';q,g,cs,groups=prepared[name];classes=rng.choice(len(groups),64,replace=True);ids=torch.tensor([int(rng.choice(groups[i])) for i in classes],device=device);qi=q[ids];gold=g[ids];c=cs[(step//2)%2]
        z=rank(qi,c);pos=z.gather(1,gold[:,None]).flatten();negative=z.masked_fill(F.one_hot(gold,len(c)).bool(),-1e4).max(-1).values
        # Match the same label across two description surfaces and protect
        # the original geometry on all candidates, not just gold positives.
        other=rank(qi,cs[1-(step//2)%2]);old=teacher[qi]@teacher[c].T;old_other=teacher[qi]@teacher[cs[1-(step//2)%2]].T
        all_ids=torch.cat((qi,*cs));anchor=(vectors(all_ids)-original[all_ids]).square().sum(-1).mean()
        loss=F.cross_entropy(z*20,gold)+.5*F.cross_entropy(other*20,gold)+.5*F.relu(.15-pos+negative).mean()+4*((z-old).square().mean()+(other-old_other).square().mean())+4*anchor
        opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(net.sent_proj.parameters(),1.,error_if_nonfinite=True);opt.step()
        if (step+1)%100==0 or step+1==a.steps:print('step',step+1,'loss',float(loss.detach()),flush=True)
    with torch.no_grad():
        v['sent_proj']=v96.qmat_dict(net.sent_proj.weight.detach().cpu().numpy());v['sent_bias']=net.sent_proj.bias.detach().cpu().tolist();net.sent_proj.weight.copy_(torch.from_numpy(v98._dequant_qmat(v['sent_proj'])).to(device))
        after=measure()
    v['model_tag']='v99_3_intent_projection_research';spec['provenance']['trained_on']='v9_9_3_class_disjoint_projection';artifact=encode(spec,payload)
    if any(sha(getattr(a,n).read_bytes())!=sha(b) for n,b in raw.items()) or any(sha(Path(f).read_bytes())!=h for f,h in aux_hashes.items()):raise ValueError('Inputs changed')
    with a.out.open('xb') as f:f.write(artifact)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256={n:sha(b) for n,b in raw.items()},auxiliary_sha256=aux_hashes,trainer_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=fingerprint(pools),artifact=a.out.as_posix(),artifact_sha256=sha(artifact),steps=a.steps,seed=SEED,device='cuda',pooled_cache_max_abs_error=parity,trainable_parameters=sum(p.numel() for p in net.sent_proj.parameters()),before=before,after_quantized=after,limitations=['Only sentence projection is trained; shared sentence embeddings can affect Score and NOUL even with frozen task heads.','Class-disjoint holdout only for this fitting stage; original pretrained model saw legacy training classes.','Centered cosine ranking is a diagnostic, not the full Rust combined ranking or acceptance gate. No registered evaluation data used for fitting.','Single seed, no formal qualification.'])
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('after',after,'artifact',report['artifact_sha256'],flush=True)


if __name__=='__main__':main()
