#!/usr/bin/env python3
"""C53: isolated residual pair applicability on exact Rust features.

Intent negatives use single-label supervision; Kit gold is weak contextual
supervision, and alternative Kit candidates are preferences, not absolute
negative labels. Fixed gates are replayed during fitting and measured again
on the serialized artifact. No registered evaluation labels are used.
"""
import argparse
import json
import hashlib
import struct
import tempfile
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_build_factual_specialist import decode
from v9_9_3_train_intent_projection import sha, SEED
from v9_9_3_train_choice_projection import make_groups
from v9_9_3_train_choice_acceptance_projection import capture, tensors, gate_replay, verify_replay, summarize, take_winner
from v9_9_3_reconstruct_kit_choice import fingerprint


FEATURES = 41


class ResidualHead(nn.Module):
    def __init__(self):
        super().__init__()
        self.hidden = nn.Linear(FEATURES, 32)
        self.output = nn.Linear(32, 1)
        nn.init.zeros_(self.output.weight)
        nn.init.zeros_(self.output.bias)

    def forward(self, features):
        return self.output(self.hidden(features).relu()).squeeze(-1).clamp(-12,12)

    def export(self):
        return dict(hidden_weights=self.hidden.weight.detach().cpu().tolist(),
                    hidden_bias=self.hidden.bias.detach().cpu().tolist(),
                    output_weights=self.output.weight.detach().cpu().flatten().tolist(),
                    output_bias=float(self.output.bias.detach().cpu().item()))


def compose(base_raw, head):
    spec,payload=decode(base_raw); ext=spec['v95']['v96']
    if any(ext.get(k) for k in ('choice_projection','factual_relation','choice_applicability')):
        raise ValueError('Expected original frozen V96 artifact')
    ext['choice_applicability']=head
    # Only the optional specialist is added. The original model tag, shared
    # weights, calibrators, and all other metadata are byte-equivalent values.
    metadata=json.dumps(spec,ensure_ascii=False,separators=(',',':')).encode()
    body=struct.pack('<I',len(metadata)|0x20000000)+metadata+payload
    raw=b'ALRSR1\0\0'+struct.pack('<HI',4,len(body))+body
    return raw+hashlib.sha256(raw).digest()


def feature_tensor(rows, captured, width, device):
    result=torch.zeros((len(rows),width,FEATURES),dtype=torch.float32)
    for i,(row,obs) in enumerate(zip(rows,captured['rows'])):
        pairs=sorted(obs['pairs'],key=lambda c:c['label'])
        values=torch.tensor([c['applicability_features'] for c in pairs],dtype=torch.float32)
        if values.shape!=(len(row['candidates']),FEATURES) or not torch.isfinite(values).all():
            raise ValueError('Invalid exact pair features')
        result[i,:len(pairs)]=values
    return result.to(device)


def modified_pairs(pairs, residual):
    return torch.cat((pairs[:,:,:5],(pairs[:,:,5]+residual.double()).unsqueeze(-1),pairs[:,:,6:]),-1)


def pair_objective(app, old_app, valid, gold, intent, kit, missing, floor):
    if not all(mask.any() for mask in (intent,kit,missing)):
        raise ValueError('All three supervision groups required')
    gold_id=gold.clamp_min(0); positive=take_winner(app,gold_id)
    negative=valid.clone(); negative.scatter_(1,gold_id[:,None],False)
    hard=app.masked_fill(~negative,-1e4).max(-1).values
    absent=app.masked_fill(~valid,-1e4).max(-1).values
    # Strong intent labels; preserve high-confidence positives and suppress
    # the hardest incorrect/absent alternatives, rather than easy negatives.
    loss=F.softplus(1.-positive[intent]).mean()+F.softplus(hard[intent]+1.).mean()+F.softplus(absent[missing]+1.).mean()
    old_gold=take_winner(old_app,gold_id)
    loss+=(old_gold[intent]-positive[intent]).relu().square().mean()*.25
    # A Kit gold choice is weak evidence of applicability, not proof that the
    # isolated observation is sufficient. Non-gold alternatives receive only
    # a relative preference target, never a negative factual label.
    floor_logit=float(np.log(floor/(1-floor)))
    loss+=.5*F.softplus(floor_logit+.5-positive[kit]).mean()+.5*F.softplus(.5+hard[kit]-positive[kit]).mean()
    loss+=.015*((app-old_app).square()*valid).sum()/valid.sum()
    return loss


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','kit','probe','out','audit','base_capture','candidate_capture'):
        p.add_argument('--'+n.replace('_','-'),type=Path,required=True)
    p.add_argument('--steps',type=int,default=600); p.add_argument('--limit-per-pool',type=int,default=128)
    a=p.parse_args()
    if a.steps<1 or any(getattr(a,n).exists() for n in ('out','audit','base_capture','candidate_capture')):raise ValueError('Invalid experiment or existing output')
    raw={n:getattr(a,n).read_bytes() for n in ('base','bundle','kit')}; v=decode(raw['base'])[0]['v95']
    groups=make_groups(json.loads(raw['bundle']),json.loads(raw['kit']),a.limit_per_pool); rows=groups['train']+groups['holdout']; train_count=len(groups['train'])
    source=source_snapshot(); probe_hash=sha(a.probe.read_bytes()); rng=np.random.default_rng(SEED); torch.manual_seed(SEED); torch.set_num_threads(4)
    # The small head fits on CPU. GPU is not required even during research.
    device=torch.device('cpu'); head=ResidualHead().to(device)
    inventory_raw=json.dumps([{k:r[k] for k in ('id','query','candidates')} for r in rows],ensure_ascii=False,separators=(',',':')).encode()
    with tempfile.TemporaryDirectory() as temp:
        inventory=Path(temp)/'inventory.json'; inventory.write_bytes(inventory_raw)
        base=capture(a.probe,a.base,inventory,source); pairs,valid,duplicate=tensors(rows,base,device)
        features=feature_tensor(rows,base,valid.shape[1],device)
        baseline=gate_replay(pairs[:,:,0],pairs,valid,duplicate,v); parity=verify_replay(baseline,base)
        print('baseline parity',parity,flush=True)
        gold=torch.tensor([r['gold'] for r in rows],device=device); pools={s:np.array([i for i,r in enumerate(groups['train']) if r['source']==s]) for s in ('intent','kit','missing')}
        kinds={s:torch.tensor([r['source']==s for r in rows],device=device) for s in pools}
        opt=torch.optim.AdamW(head.parameters(),lr=.003,weight_decay=.01)
        before=summarize(rows,base,train_count); print('before',before,flush=True)
        threshold=float(v['v96']['accept_threshold_v96']); threshold_logit=float(np.log(threshold/(1-threshold)))
        for step in range(a.steps):
            ids=torch.tensor(np.concatenate([rng.choice(pool,32,replace=len(pool)<32) for pool in pools.values()]),device=device)
            residual=head(features[ids]); changed=modified_pairs(pairs[ids],residual)
            app=changed[:,:,5]; target=gold[ids]; masks=[kinds[s][ids] for s in ('intent','kit','missing')]
            loss=pair_objective(app,pairs[ids,:,5],valid[ids],target,*masks,v['v96']['min_pair_app_floor'])
            replay=gate_replay(changed[:,:,0],changed,valid[ids],duplicate[ids],v)
            # Preserve actual accepted intent positives and discourage acceptance
            # of absent candidates through the complete frozen acceptance head.
            retained=masks[0]&baseline['accepted'][ids]&(baseline['winner'][ids]==target)
            if retained.any():
                loss+=.5*F.softplus(threshold_logit-take_winner(replay['logits'],target.clamp_min(0))[retained]).mean()
            distribution=(replay['rank']/.15).softmax(-1)
            risk=distribution*replay['floor']*F.softplus(replay['logits']-threshold_logit)
            loss+=.5*risk[masks[2]].sum(-1).mean()
            opt.zero_grad(); loss.backward(); torch.nn.utils.clip_grad_norm_(head.parameters(),1.,error_if_nonfinite=True); opt.step()
            if (step+1)%100==0 or step+1==a.steps: print('step',step+1,'loss',float(loss.detach()),flush=True)
        artifact=compose(raw['base'],head.export()); model=Path(temp)/'candidate.alrsr1'; model.write_bytes(artifact)
        candidate=capture(a.probe,model,inventory,source); observed,_,_=tensors(rows,candidate,device)
        candidate_features=feature_tensor(rows,candidate,valid.shape[1],device)
        if not torch.equal(features,candidate_features):raise ValueError('Frozen feature representation changed')
        with torch.no_grad(): predicted=modified_pairs(pairs,head(features))
        error=float((predicted[:,:,5]-observed[:,:,5]).abs()[valid].max())
        if error>1e-4:raise ValueError(f'Serialized specialist logit mismatch {error}')
        candidate_parity=verify_replay(gate_replay(observed[:,:,0],observed,valid,duplicate,v),candidate)
        after=summarize(rows,candidate,train_count); print('after Rust',after,'logit error',error,flush=True)
        if any(sha(getattr(a,n).read_bytes())!=sha(b) for n,b in raw.items()) or sha(a.probe.read_bytes())!=probe_hash:raise ValueError('Inputs changed')
    for path,data in ((a.base_capture,base),(a.candidate_capture,candidate)):
        with path.open('x',encoding='utf8') as f:json.dump(data,f,separators=(',',':'));f.write('\n')
    with a.out.open('xb') as f:f.write(artifact)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,
        input_sha256={n:sha(b) for n,b in raw.items()},probe_sha256=probe_hash,trainer_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=fingerprint(groups),
        probe_inventory_sha256=sha(inventory_raw),candidate_sha256=sha(artifact),candidate_bytes=len(artifact),base_bytes=len(raw['base']),steps=a.steps,seed=SEED,
        baseline_replay=parity,candidate_replay=candidate_parity,head_logit_max_abs_error=error,base_capture_sha256=sha(a.base_capture.read_bytes()),
        candidate_capture_sha256=sha(a.candidate_capture.read_bytes()),before=before,after_rust=after,
        limitations=['Kit gold labels are weak applicability supervision because the observation alone may omit policy context; non-gold Kit options receive relative preference only.',
                     'Gold-removed intent pools are derived negatives. Class/family holdout is within legacy development data.',
                     'No production activation or change to acceptance thresholds; registered evaluation is separate.'])
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('candidate',report['candidate_sha256'],flush=True)


if __name__=='__main__':main()
