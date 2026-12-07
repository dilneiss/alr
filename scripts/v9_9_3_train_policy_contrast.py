#!/usr/bin/env python3
"""C54: contrastive pair training with a fail-closed development selector.

Select only on the inner development partition; never on registered metrics
or the outer report partition. A zero residual is the default if there is
no safe improvement. Unknown pair labels are masked, not treated as false.
"""
import argparse
import copy
import json
import math
import tempfile
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

from v9_9_3_build_evidence import source_snapshot
from v9_9_3_build_factual_specialist import decode
from v9_9_3_build_policy_contrast import validate
from v9_9_3_train_choice_projection import make_groups
from v9_9_3_train_intent_projection import sha, SEED
from v9_9_3_train_choice_acceptance_projection import capture, tensors, gate_replay, verify_replay, take_winner
from v9_9_3_train_choice_applicability import ResidualHead, compose, feature_tensor, modified_pairs
from v9_9_3_reconstruct_kit_choice import fingerprint


def partition(bundle, kit, policy):
    legacy=make_groups(bundle,kit,128)
    # Inner split is query-disjoint, not class-disjoint; keep a derived missing
    # pool with its parent. Outer class-disjoint holdout is never selected on.
    groups={s:list(policy[s]) for s in ('fit','select','report')}
    for r in legacy['train']:
        if r['source']=='kit': continue
        parent=r['query']
        s='select' if int(sha(('c54-inner:'+parent).encode())[:8],16)%4==0 else 'fit'
        groups[s].append(r)
    groups['report'].extend(legacy['holdout'])
    for s,rows in groups.items():
        if not {'intent','missing','policy'} <= {r['source'] for r in rows}: raise ValueError('Missing group family in '+s)
    ids=[r['id'] for rows in groups.values() for r in rows]
    if len(ids)!=len(set(ids)):raise ValueError('Duplicate IDs')
    queries={s:{r['query'] for r in rows} for s,rows in groups.items()}
    if any(queries[a]&queries[b] for a,b in [('fit','select'),('fit','report'),('select','report')]):raise ValueError('Query overlap')
    return groups


def correct_accepted(state,gold):
    return state['accepted'] & (gold>=0) & (state['winner']==gold)


def selection_metrics(old,new,gold,policy):
    old_good=correct_accepted(old,gold); new_good=correct_accepted(new,gold)
    old_bad=old['accepted']&~old_good; new_bad=new['accepted']&~new_good
    retained_losses=int((old_good&~new_good).sum())
    new_bad_ids=int((new_bad&~old_bad).sum())
    policy_gain=int((new_good&policy).sum()-(old_good&policy).sum())
    bad_recovered=int((old_bad&~new_bad).sum())
    correct_gain=int(new_good.sum()-old_good.sum())
    return dict(retained_losses=retained_losses,new_bad_accepts=new_bad_ids,policy_correct_gain=policy_gain,
                bad_accepts_recovered=bad_recovered,correct_gain=correct_gain,
                eligible=retained_losses==0 and new_bad_ids==0 and (correct_gain>0 or bad_recovered>0))


def pair_targets(rows,width):
    target=torch.full((len(rows),width),-1,dtype=torch.long)
    for i,r in enumerate(rows):
        n=len(r['candidates']); source=r['source']
        if source=='policy':target[i,:n]=torch.tensor(r['pair_labels'])
        elif source in ('intent','missing'):
            target[i,:n]=0
            if r['gold']>=0:target[i,r['gold']]=1
        # Kit is report-only; no inferred pair negatives.
    return target


def balanced_pair_loss(app,labels):
    pos=labels==1; neg=labels==0
    if not pos.any() or not neg.any():raise ValueError('Missing explicit pair classes')
    return F.softplus(1.-app[pos]).mean()+F.softplus(1.+app[neg]).mean()


def summarize(rows,state,ids,gold):
    result={}
    for kind in ('intent','missing','kit','policy:unique','policy:absent','policy:ambiguous','policy:unknown'):
        chosen=[i for i in ids if (rows[i]['source']+(':'+rows[i]['status'] if rows[i]['source']=='policy' else ''))==kind]
        if not chosen:continue
        chosen=torch.tensor(chosen,dtype=torch.long); correct=correct_accepted(state,gold)[chosen]; accepted=state['accepted'][chosen]
        result[kind]=dict(rows=len(chosen),correct_accepted=int(correct.sum()),accepted=int(accepted.sum()),
                          incorrect_or_unlicensed_accepted=int((accepted&~correct).sum()))
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','kit','policy','probe','out','audit','base_capture','candidate_capture'):
        p.add_argument('--'+n.replace('_','-'),type=Path,required=True)
    p.add_argument('--steps',type=int,default=400);a=p.parse_args()
    if a.steps<100 or a.steps%100 or any(getattr(a,n).exists() for n in ('out','audit','base_capture','candidate_capture')):raise ValueError('Invalid experiment')
    raw={n:getattr(a,n).read_bytes() for n in ('base','bundle','kit','policy')}; v=decode(raw['base'])[0]['v95']; policy=json.loads(raw['policy'])
    if policy['development_only'] is not True or policy['formal_qualification'] is not False or fingerprint(policy['groups'])!=policy['inventory_sha256']:raise ValueError('Policy lineage mismatch')
    validate(policy['groups']); groups=partition(json.loads(raw['bundle']),json.loads(raw['kit']),policy['groups']); rows=sum(groups.values(),[])
    fit_count=len(groups['fit']); sel_end=fit_count+len(groups['select']); sel=torch.arange(fit_count,sel_end); report_ids=range(sel_end,len(rows))
    source=source_snapshot(); probe_hash=sha(a.probe.read_bytes()); rng=np.random.default_rng(SEED); torch.manual_seed(SEED); torch.set_num_threads(4)
    device=torch.device('cpu'); head=ResidualHead(); opt=torch.optim.AdamW(head.parameters(),lr=.002,weight_decay=.01)
    inventory_raw=json.dumps([{k:r[k] for k in ('id','query','candidates')} for r in rows],ensure_ascii=False,separators=(',',':')).encode()
    with tempfile.TemporaryDirectory() as temp:
        inventory=Path(temp)/'inventory.json';inventory.write_bytes(inventory_raw)
        base=capture(a.probe,a.base,inventory,source); pairs,valid,duplicate=tensors(rows,base,device); features=feature_tensor(rows,base,valid.shape[1],device)
        baseline=gate_replay(pairs[:,:,0],pairs,valid,duplicate,v); parity=verify_replay(baseline,base); print('baseline replay',parity,flush=True)
        gold=torch.tensor([r['gold'] for r in rows]); labels=pair_targets(rows,valid.shape[1]); is_policy=torch.tensor([r['source']=='policy' for r in rows]);
        pools={s:np.array([i for i,r in enumerate(groups['fit']) if r['source']==s]) for s in ('intent','missing','policy')}
        threshold=math.log(v['v96']['accept_threshold_v96']/(1-v['v96']['accept_threshold_v96'])); floor=math.log(v['v96']['min_pair_app_floor']/(1-v['v96']['min_pair_app_floor']))
        def replay(ids,scale=1.):
            residual=(head.output(head.hidden(features[ids]).relu()).squeeze(-1)*scale).clamp(-12,12)
            changed=modified_pairs(pairs[ids],residual)
            return changed,gate_replay(changed[:,:,0],changed,valid[ids],duplicate[ids],v)
        old_sel={k:x[sel] for k,x in baseline.items()}; trials=[]; best=None
        for step in range(1,a.steps+1):
            ids=torch.tensor(np.concatenate([rng.choice(pool,24,replace=len(pool)<24) for pool in pools.values()]))
            changed,new=replay(ids); app=changed[:,:,5]; g=gold[ids]; known=labels[ids]; pol=is_policy[ids]; old_app=pairs[ids,:,5]
            # Policy pair targets only use explicitly known facts. For legacy
            # intent, supervise hard alternatives rather than all easy pairs.
            loss=balanced_pair_loss(app[pol],known[pol]); intent=~pol&(g>=0); missing=~pol&(g<0)
            pos=take_winner(app,g.clamp_min(0)); old_pos=take_winner(old_app,g.clamp_min(0))
            hard=app.masked_fill(known!=0,-1e4).max(-1).values
            loss+=.25*F.softplus(1.-pos[intent]).mean()+.5*F.softplus(hard[intent]+1.).mean()+F.softplus(hard[missing]+1.).mean()
            old_good=correct_accepted({k:x[ids] for k,x in baseline.items()},g); retained=old_good&~pol
            if retained.any():
                new_logits=take_winner(new['logits'],g.clamp_min(0)); old_logits=take_winner(baseline['logits'][ids],g.clamp_min(0))
                # Strong retention protects pair floor, gate margin and rank.
                loss+=8*(old_pos[retained]-pos[retained]).relu().square().mean()
                loss+=4*(torch.minimum(old_logits[retained],torch.full_like(old_logits[retained],threshold+.5))-new_logits[retained]).relu().square().mean()
                loss+=4*(floor+.05-pos[retained]).relu().square().mean()
                ranking=new['rank'][retained]; targets=g[retained]; other=ranking.clone();other.scatter_(1,targets[:,None],-1e4)
                loss+=4*(other.max(-1).values+.01-take_winner(ranking,targets)).relu().square().mean()
            # Group-level abstention for ambiguous or unknown policies is
            # separate from pair truth. Keep the fixed deployed gate.
            absent=g<0; risk=(new['rank']/.15).softmax(-1)*new['floor']*F.softplus(new['logits']-threshold)
            loss+=risk[absent].sum(-1).mean()+.05*((app-old_app).square()*valid[ids]).sum()/valid[ids].sum()
            opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(head.parameters(),1.,error_if_nonfinite=True);opt.step()
            if step%100==0:
                with torch.no_grad():
                    for scale in (.0625,.125,.25,.5,1.):
                        _,candidate=replay(sel,scale); m=selection_metrics(old_sel,candidate,gold[sel],is_policy[sel]); trial=dict(step=step,scale=scale,**m);trials.append(trial)
                        if m['eligible']:
                            score=(m['policy_correct_gain'],m['correct_gain'],m['bad_accepts_recovered'],-scale,-step)
                            if best is None or score>best[0]:best=(score,copy.deepcopy(head.state_dict()),trial)
                print('step',step,'loss',float(loss.detach()),'eligible',sum(t['eligible'] for t in trials),flush=True)
        selected=best[2] if best else None; before={s:summarize(rows,baseline,ids,gold) for s,ids in [('fit',range(fit_count)),('select',sel.tolist()),('report',report_ids)]}
        after=None; candidate_parity=None; error=None; candidate=None; artifact=None
        if best:
            head.load_state_dict(best[1]); scale=selected['scale']
            with torch.no_grad():head.output.weight.mul_(scale);head.output.bias.mul_(scale)
            artifact=compose(raw['base'],head.export()); path=Path(temp)/'candidate.alrsr1';path.write_bytes(artifact)
            candidate=capture(a.probe,path,inventory,source); observed,_,_=tensors(rows,candidate,device)
            if not torch.equal(features,feature_tensor(rows,candidate,valid.shape[1],device)):raise ValueError('Frozen features changed')
            with torch.no_grad():pred=modified_pairs(pairs,head(features));error=float((pred[:,:,5]-observed[:,:,5]).abs()[valid].max())
            if error>1e-4:raise ValueError('Serialized head mismatch')
            result=gate_replay(observed[:,:,0],observed,valid,duplicate,v);candidate_parity=verify_replay(result,candidate)
            actual=selection_metrics(old_sel,{k:x[sel] for k,x in result.items()},gold[sel],is_policy[sel])
            if actual!={k:v for k,v in selected.items() if k not in ('step','scale')}:raise ValueError('Rust selection outcome mismatch')
            after={s:summarize(rows,result,ids,gold) for s,ids in [('fit',range(fit_count)),('select',sel.tolist()),('report',report_ids)]}
            print('selected',selected,'report',after['report'],flush=True)
        if any(sha(getattr(a,n).read_bytes())!=sha(b) for n,b in raw.items()) or sha(a.probe.read_bytes())!=probe_hash:raise ValueError('Input changed')
    with a.base_capture.open('x',encoding='utf8') as f:json.dump(base,f,separators=(',',':'));f.write('\n')
    if candidate is not None:
        with a.candidate_capture.open('x',encoding='utf8') as f:json.dump(candidate,f,separators=(',',':'));f.write('\n')
        with a.out.open('xb') as f:f.write(artifact)
    audit=dict(development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot_sha256=source,input_sha256={n:sha(b) for n,b in raw.items()},
        probe_sha256=probe_hash,trainer_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=fingerprint(groups),partition_counts={k:len(v) for k,v in groups.items()},
        baseline_replay=parity,candidate_replay=candidate_parity,head_logit_max_abs_error=error,steps=a.steps,seed=SEED,trials=trials,selected=selected,
        base_capture_sha256=sha(a.base_capture.read_bytes()),candidate_capture_sha256=sha(a.candidate_capture.read_bytes()) if candidate else None,
        candidate_sha256=sha(artifact) if artifact else None,before=before,after=after,
        limitations=['Synthetic author-defined policies, not independently adjudicated external examples.','Inner legacy intent split is query-disjoint, not class-disjoint; outer class-disjoint report split is not used for selection.','Selector requires no newly lost correct acceptance or newly incorrect acceptance on inner development rows; not a production guarantee.'])
    with a.audit.open('x',encoding='utf8') as f:json.dump(audit,f,indent=2);f.write('\n')
    print('selected',selected,'candidate',audit['candidate_sha256'],flush=True)


if __name__=='__main__':main()
