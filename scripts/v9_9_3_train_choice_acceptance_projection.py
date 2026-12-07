#!/usr/bin/env python3
"""C52: learn an isolated projection against the full frozen Rust acceptance gate.

Capture exact pair features from Rust on development-only inventories. The
only approximation during fitting is the change in projected cosine obtained
from the Torch backbone. Verify baseline replay and re-run the Rust probe on
the quantized artifact; never use registered evaluation cases for fitting.
"""
import argparse
import json
import subprocess
import tempfile
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

import v9_6_train_pytorch as v96
import v9_8_calibrate_and_train as v98
from v9_9_3_build_evidence import source_snapshot
from v9_9_3_build_factual_specialist import decode
from v9_9_3_build_choice_projection import compose
from v9_9_3_merge_factual_relations import encode
from v9_9_3_train_intent_projection import sha, SEED
from v9_9_3_train_choice_projection import make_groups
from v9_9_3_reconstruct_kit_choice import fingerprint


FIELDS = ('cc', 'cos', 'mq', 'mc', 'cross', 'app', 'ent', 'con', 'neg')


def gate_replay(cos, pairs, valid, duplicate, spec):
    """Reconstruct ranking and all 12 features for each hypothetical winner.

    The actual winner's vector uses the actual runner-up. Other candidates
    use the highest-ranked alternative for the differentiable risk surrogate.
    """
    gate, ext = spec['choice_gate'], spec['v96']
    w = gate['rank_weights']; topk = max(2, gate['rerank_top_k'])
    cc, raw, mq, mc, cross, app, ent, con, neg = pairs.unbind(-1)
    fast = (w[0]*cos+w[1]*mq+w[2]*mc-.65*neg).masked_fill(~valid, -1e4)
    order = fast.argsort(dim=-1, descending=True, stable=True)[:, :topk]
    selected = torch.zeros_like(valid).scatter(1, order, True) & valid
    mean = (cross*selected).sum(-1, keepdim=True)/selected.sum(-1, keepdim=True)
    reranked = w[0]*cos+w[1]*mq+w[2]*mc+w[3]*(cross-mean).sigmoid()+w[4]*app.sigmoid()-.75*neg
    final = torch.where(selected, reranked, fast)
    rank = final.masked_fill(~selected, -1e4)
    ranked = rank.argsort(dim=-1, descending=True, stable=True)
    winner, second = ranked[:, 0], ranked[:, 1]
    idx = torch.arange(valid.shape[1], device=valid.device)[None, :]
    runner = torch.where(idx == winner[:, None], second[:, None], winner[:, None])
    k = valid.sum(-1, keepdim=True)
    prob = (final/max(.05, gate['score_temp'])).softmax(-1)
    excess = ((prob*k).clamp_min(1e-6).log()/5.5).clamp(0, 1)
    cc_mean = (cc*valid).sum(-1, keepdim=True)/k
    cc_std = (((cc-cc_mean).square()*valid).sum(-1, keepdim=True)/k).sqrt().clamp_min(.04)
    z = ((cc-cc_mean)/cc_std).clamp(-2, 6)*(k-1)/(k+2)
    app_prob = app.sigmoid()
    feats = torch.stack((cc, raw, mq, mc, app_prob, cross.sigmoid(), excess,
                         (cc-cc.gather(1, runner)).clamp_min(0), z,
                         (app_prob-app_prob.gather(1, runner)).clamp(-.5, 1),
                         (ent-con).clamp(-1, 1), neg), -1)
    aw = torch.as_tensor(ext['accept_weights_v96'], device=cos.device, dtype=cos.dtype)
    logits = ext['platt_a_v96']*((feats*aw).sum(-1)+ext['accept_bias_v96'])+ext['platt_b_v96']
    floor = (app_prob >= ext['min_pair_app_floor']) & ((cc >= ext['min_cos_centered_floor']) | (mq >= gate['min_cos_floor']+.10)) & (neg < .5)
    ambiguous = duplicate[torch.arange(len(winner), device=cos.device), winner, second] | ((rank.gather(1,winner[:,None])-rank.gather(1,second[:,None])).abs().flatten()<1e-4)
    accepted = floor.gather(1,winner[:,None]).flatten() & ~ambiguous & (logits.gather(1,winner[:,None]).flatten().sigmoid() >= ext['accept_threshold_v96'])
    return dict(fast=fast, rank=rank, selected=selected, winner=winner, features=feats,
                logits=logits, floor=floor, accepted=accepted, ambiguous=ambiguous)


def take_winner(matrix, winner):
    return matrix[torch.arange(len(winner), device=winner.device), winner]


def objective(current, old, gold, spec):
    present = gold >= 0; absent = ~present
    if not present.any() or not absent.any():
        raise ValueError('Present and absent rows required')
    chosen = gold.clamp_min(0)
    selected = present & take_winner(current['selected'], chosen)
    loss = F.cross_entropy(current['fast'][present]/.15, gold[present])
    if selected.any():
        loss += F.cross_entropy(current['rank'][selected]/.15, gold[selected])
    ext = spec['v96']; threshold = torch.logit(torch.tensor(ext['accept_threshold_v96'], device=gold.device))
    # Optimize gold acceptance only when the immutable pair floors allow it.
    feasible = selected & take_winner(current['floor'], chosen)
    if feasible.any():
        logit = take_winner(current['logits'], chosen)
        loss += F.softplus(threshold-logit[feasible]).mean()
    # Smooth expected risk across competing shortlisted candidates, not just
    # the discrete winner. Frozen floors remain hard masks.
    distribution = (current['rank']/.15).softmax(-1)
    wrong = torch.arange(distribution.shape[1], device=gold.device)[None,:] != gold[:,None]
    risk = distribution*current['floor']*wrong*F.softplus(current['logits']-threshold)
    loss += 2*risk[absent].sum(-1).mean()+risk[present].sum(-1).mean()
    retained = present & old['accepted'] & (old['winner']==gold) & selected
    if retained.any():
        now = take_winner(current['logits'], chosen); before = take_winner(old['logits'], chosen)
        loss += (before[retained]-now[retained]).relu().square().mean()
    return loss


def capture(probe, model, inventory, expected_source):
    before = sha(model.read_bytes()); probe_hash = sha(probe.read_bytes())
    result = subprocess.run([str(probe.resolve()), str(model.resolve()), str(inventory.resolve())],
                            capture_output=True, check=True, timeout=600)
    data = json.loads(result.stdout)
    if (data['artifact_sha256'] != before or data['inventory_sha256'] != sha(inventory.read_bytes())
            or data['source_snapshot'] != expected_source or source_snapshot() != expected_source
            or sha(model.read_bytes()) != before or sha(probe.read_bytes()) != probe_hash):
        raise ValueError('Capture identity mismatch')
    return data


def tensors(rows, captured, device):
    if [r['id'] for r in rows] != [r['id'] for r in captured['rows']]:
        raise ValueError('Capture inventory mismatch')
    width = max(len(r['candidates']) for r in rows)
    pairs = torch.zeros((len(rows),width,len(FIELDS)), dtype=torch.float64)
    valid = torch.zeros((len(rows),width), dtype=torch.bool)
    duplicate = torch.zeros((len(rows),width,width), dtype=torch.bool)
    for i,(r,observed) in enumerate(zip(rows,captured['rows'])):
        n = len(r['candidates']); valid[i,:n] = True
        ordered = sorted(observed['pairs'],key=lambda c:c['label'])
        if [c['label'] for c in ordered] != [f'{j:08}' for j in range(n)]:
            raise ValueError('Capture candidate mismatch')
        pairs[i,:n] = torch.tensor([[c[f] for f in FIELDS] for c in ordered],dtype=torch.float64)
        duplicate[i,:n,:n] = torch.tensor([[a==b for b in r['candidates']] for a in r['candidates']])
    if not torch.isfinite(pairs).all():
        raise ValueError('Non-finite capture')
    return pairs.to(device),valid.to(device),duplicate.to(device)


def verify_replay(replay, captured):
    rows = captured['rows']; winner = replay['winner']; device = winner.device
    observed = torch.tensor([r['features'] for r in rows],dtype=torch.float64,device=device)
    error = float((take_winner(replay['features'],winner)-observed).abs().max())
    p_error = float((take_winner(replay['logits'],winner).sigmoid()-torch.tensor([r['p_accept'] for r in rows],dtype=torch.float64,device=device)).abs().max())
    winner_mismatch = sum(int(w)!=int(r['winner']) for w,r in zip(winner.tolist(),rows))
    accepted_mismatch = sum(a!=r['accepted'] for a,r in zip(replay['accepted'].tolist(),rows))
    if winner_mismatch or accepted_mismatch or error>1e-7 or p_error>1e-7:
        raise ValueError(f'Rust replay mismatch: {winner_mismatch=} {accepted_mismatch=} {error=} {p_error=}')
    return dict(rows=len(rows),feature_max_abs_error=error,probability_max_abs_error=p_error,
                winner_mismatches=winner_mismatch,acceptance_mismatches=accepted_mismatch)


def summarize(rows, captured, train_count):
    result = {}
    for split, start, end in [('train',0,train_count),('holdout',train_count,len(rows))]:
        for source in ('intent','kit','missing'):
            group = [(r,o) for r,o in zip(rows[start:end],captured['rows'][start:end]) if r['source']==source]
            correct = [r['gold']==int(o['winner']) for r,o in group]
            accepted = [o['accepted'] for _,o in group]
            result[split+':'+source] = dict(rows=len(group),top1_correct=sum(correct) if source!='missing' else None,
                accepted=sum(accepted),correct_accepted=sum(a and c for a,c in zip(accepted,correct)) if source!='missing' else None)
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','kit','probe','out','audit','base_capture','candidate_capture'):
        p.add_argument('--'+n.replace('_','-'),type=Path,required=True)
    p.add_argument('--steps',type=int,default=400); p.add_argument('--limit-per-pool',type=int,default=128)
    a=p.parse_args()
    if a.steps<1 or any(getattr(a,n).exists() for n in ('out','audit','base_capture','candidate_capture')):
        raise ValueError('Invalid experiment or existing output')
    raw={n:getattr(a,n).read_bytes() for n in ('base','bundle','kit')}; spec,payload=decode(raw['base']); v=spec['v95']
    groups=make_groups(json.loads(raw['bundle']),json.loads(raw['kit']),a.limit_per_pool); rows=groups['train']+groups['holdout']; train_count=len(groups['train'])
    source=source_snapshot(); probe_hash=sha(a.probe.read_bytes()); rng=np.random.default_rng(SEED); torch.manual_seed(SEED); torch.set_num_threads(4)
    if not torch.cuda.is_available(): raise RuntimeError('Offline CUDA training unavailable')
    device=torch.device('cuda'); cache=a.bundle.resolve().parent; vocab=cache/'v9_5_sp_vocab_24576.json'; init=cache/'v9_5_e5_subword_init.npz'
    aux={f.name:sha(f.read_bytes()) for f in (vocab,init)}
    # Gold and split are deliberately omitted from the runtime probe input.
    inventory_raw=json.dumps([{k:r[k] for k in ('id','query','candidates')} for r in rows],ensure_ascii=False,separators=(',',':')).encode()
    with tempfile.TemporaryDirectory() as temp:
        inventory=Path(temp)/'inventory.json'; inventory.write_bytes(inventory_raw)
        base=capture(a.probe,a.base,inventory,source); pairs,valid,duplicate=tensors(rows,base,device)
        baseline=gate_replay(pairs[:,:,0],pairs,valid,duplicate,v); parity=verify_replay(baseline,base)
        print('Exact Rust baseline replay',parity,flush=True)
        tok=v96.UnigramViterbiFast(vocab); net,_,_=v98.load_alrsr1_into_net(a.base,np.load(init)['emb_24576'].astype(np.float32),device); net.eval()
        texts=list(dict.fromkeys(s for r in rows for s in [r['query'],*r['candidates']])); lookup={s:i for i,s in enumerate(texts)}
        pooled=[]; original=[]
        with torch.no_grad():
            for start in range(0,len(texts),64):
                enc=[tok.encode_wrapped(s) for s in texts[start:start+64]]
                x,sv,_,mask=v98.precompute_stage1_cache(net,torch.tensor([e[0] for e in enc],device=device),torch.tensor([e[1] for e in enc]),batch_size=64)
                x=x.float(); attn=net.attn_pool(x).squeeze(-1).masked_fill(~mask,-1e4).softmax(-1).unsqueeze(-1)
                pooled.append((attn*x).sum(1)+net.cls_mix*x[:,0,:]); original.append(sv)
            pooled=torch.cat(pooled); original=torch.cat(original); center=torch.tensor(v['v96']['sent_mean'],device=device)
            q=torch.tensor([lookup[r['query']] for r in rows],device=device)
            c=torch.stack([F.pad(torch.tensor([lookup[s] for s in r['candidates']],device=device),(0,valid.shape[1]-len(r['candidates']))) for r in rows])
            gold=torch.tensor([r['gold'] for r in rows],device=device)
            old_vec=F.normalize(F.normalize(net.sent_proj(pooled),dim=-1)-center,dim=-1)
            old_cos=(old_vec[q,None]*old_vec[c]).sum(-1)
        for param in net.parameters(): param.requires_grad_(False)
        for param in net.sent_proj.parameters(): param.requires_grad_(True)
        def infer(ids):
            vec=F.normalize(F.normalize(net.sent_proj(pooled),dim=-1)-center,dim=-1)
            cos=(vec[q[ids],None]*vec[c[ids]]).sum(-1)
            return gate_replay((pairs[ids,:,0]+(cos-old_cos[ids]).double()).clamp(-1,1),pairs[ids],valid[ids],duplicate[ids],v)
        pools={s:np.array([i for i,r in enumerate(groups['train']) if r['source']==s]) for s in ('intent','kit','missing')}
        opt=torch.optim.AdamW(net.sent_proj.parameters(),lr=2e-4,weight_decay=0.)
        before=summarize(rows,base,train_count); print('before',before,flush=True)
        for step in range(a.steps):
            ids=torch.tensor(np.concatenate([rng.choice(pool,16,replace=len(pool)<16) for pool in pools.values()]),device=device)
            current=infer(ids); old={k:value[ids] for k,value in baseline.items()}
            replay_ids=torch.unique(torch.cat((q[ids],c[ids][valid[ids]])))
            anchor=(F.normalize(net.sent_proj(pooled[replay_ids]),dim=-1)-original[replay_ids]).square().sum(-1).mean()
            loss=objective(current,old,gold[ids],v)+4*anchor
            opt.zero_grad(); loss.backward(); torch.nn.utils.clip_grad_norm_(net.sent_proj.parameters(),1.,error_if_nonfinite=True); opt.step()
            if (step+1)%100==0 or step+1==a.steps: print('step',step+1,'loss',float(loss.detach()),flush=True)
        v['sent_proj']=v96.qmat_dict(net.sent_proj.weight.detach().cpu().numpy()); v['sent_bias']=net.sent_proj.bias.detach().cpu().tolist()
        artifact=compose(raw['base'],encode(spec,payload)); candidate_path=Path(temp)/'candidate.alrsr1'; candidate_path.write_bytes(artifact)
        candidate=capture(a.probe,candidate_path,inventory,source); after=summarize(rows,candidate,train_count)
        if any(sha(getattr(a,n).read_bytes())!=sha(b) for n,b in raw.items()) or any(sha(f.read_bytes())!=aux[f.name] for f in (vocab,init)) or sha(a.probe.read_bytes())!=probe_hash:
            raise ValueError('Inputs changed')
    for path,data in ((a.base_capture,base),(a.candidate_capture,candidate)):
        with path.open('x',encoding='utf8') as f: json.dump(data,f,separators=(',',':')); f.write('\n')
    with a.out.open('xb') as f: f.write(artifact)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,
        input_sha256={n:sha(b) for n,b in raw.items()},auxiliary_sha256=aux,probe_sha256=probe_hash,trainer_sha256=sha(Path(__file__).read_bytes()),
        inventory_sha256=fingerprint(groups),probe_inventory_sha256=sha(inventory_raw),candidate_sha256=sha(artifact),steps=a.steps,seed=SEED,
        baseline_replay=parity,base_capture_sha256=sha(a.base_capture.read_bytes()),candidate_capture_sha256=sha(a.candidate_capture.read_bytes()),before=before,after_rust_quantized=after,
        limitations=['Only the Torch projected-cosine delta is approximate during fitting; exact Rust captures are used for the baseline and final artifact.',
                     'Frozen pair floors cannot be repaired by the projection. Gold-removed intent rows are derived negatives, not independent OOD labels.',
                     'Class/family holdout is within legacy development data; no independent qualification.'])
    with a.audit.open('x',encoding='utf8') as f: json.dump(report,f,indent=2); f.write('\n')
    print('after exact Rust',after,'candidate',report['candidate_sha256'],flush=True)


if __name__=='__main__': main()
