#!/usr/bin/env python3
"""C34: train the candidate-conditioned Choice cross representation against
the deployed bounded combined ranking, with repaired question-local examples.

The shared encoder, retrieval shortlist, applicability head and operating
points stay frozen. PyTorch approximates the Rust shortlist/rank (omits the
structural command-negation penalty); full Rust validation is mandatory.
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

POOLS=('banking77_tr','clinc150_tr','v96_en_tr','v96_pt_tr','v96_comp_en_tr','v96_comp_pt_tr','v96_cross_en2pt_tr','v96_cross_pt2en_tr')


def sha(raw):return hashlib.sha256(raw).hexdigest()


def kit_rows(corpus):
    if corpus.get('development_only') is not True or corpus.get('formal_qualification') is not False or any(fingerprint(corpus[s])!=corpus[s+'_inventory_sha256'] for s in ('train','holdout')):raise ValueError('Kit lineage mismatch')
    if {r['family'] for r in corpus['train']} & {r['family'] for r in corpus['holdout']}:raise ValueError('Kit family overlap')
    out={}
    for split in ('train','holdout'):
        out[split]=[]
        for row in corpus[split]:
            req=row['request'];q=req['questions']['routing'];c=q['criteria'];labels=sorted(c);obs=[e['excerpt'] for e in req['evidence'] if e['id']==row['observation_id']]
            if len(obs)!=1 or row['gold'] not in c or not 2<=len(c)<=14:raise ValueError('Invalid reconstructed group')
            out[split].append(dict(id=row['id'],family=row['family'],query=obs[0],candidates=[c[l] for l in labels],gold=labels.index(row['gold']),source='kit'))
    return out


def combined_rank(fast,choice,app,mask,weights):
    mean=(choice*mask).sum(-1,keepdim=True)/mask.sum(-1,keepdim=True)
    return (fast+weights[3]*(choice-mean).sigmoid()+weights[4]*app.sigmoid()).masked_fill(~mask,-1e4)


def missing_intent_group(row):
    """Remove the only labelled applicable option from a single-label pool.

    Do not synthesize missing cases from Kit policies: their alternatives may
    be conditionally applicable or require context absent from the observation.
    """
    if row['source']!='intent' or not 0<=row['gold']<len(row['candidates']) or len(row['candidates'])<3:
        raise ValueError('Expected single-label intent group with at least three candidates')
    candidates=[s for i,s in enumerate(row['candidates']) if i!=row['gold']]
    if key(row['candidates'][row['gold']]) in {key(s) for s in candidates}:
        raise ValueError('Duplicate gold description in missing pool')
    return {**row,'id':row['id']+':missing','candidates':candidates,'gold':-1,'source':'missing'}


def applicability_loss(app,valid,gold,intent,missing):
    """Balanced positive and hard-negative losses, with no labels for Kit."""
    if not intent.any() or not missing.any():raise ValueError('Both intent and missing groups required')
    if not (gold[intent]>=0).all() or not (gold[missing]==-1).all():raise ValueError('Invalid applicability targets')
    pos=app[intent].gather(1,gold[intent,None]).squeeze(1)
    negative=valid[intent].clone();negative.scatter_(1,gold[intent,None],False)
    if not negative.any(-1).all() or not valid[missing].any(-1).all():raise ValueError('Empty negative pool')
    hard=app[intent].masked_fill(~negative,-1e4).max(-1).values
    absent=app[missing].masked_fill(~valid[missing],-1e4).max(-1).values
    return F.softplus(-pos).mean()+.5*F.softplus(hard).mean()+.5*F.softplus(absent).mean()


def positive_retention_loss(app,cross,old_app,old_cross,gold,intent):
    """Protect absolute gold logits, not only the centered ranking.

    Both absolute scores enter the frozen Rust acceptance head. Retain the
    original gold cross logit in both directions and penalize reductions in
    gold applicability. The latter can still improve on weak teacher scores.
    """
    if not intent.any() or not (gold[intent]>=0).all():raise ValueError('Missing positive retention targets')
    def take(x):return x[intent].gather(1,gold[intent,None]).squeeze(1)
    return (take(old_app)-take(app)).relu().square().mean()+(take(old_cross)-take(cross)).square().mean()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','kit','out','audit'):p.add_argument('--'+n,type=Path,required=True)
    p.add_argument('--steps',type=int,default=400)
    p.add_argument('--missing-supervision',action='store_true',help='Train applicability with gold-removed intent pools, without changing operating points')
    p.add_argument('--protect-positive',action='store_true',help='Retain gold absolute logits in the frozen acceptance feature space')
    a=p.parse_args()
    if a.protect_positive and not a.missing_supervision:raise ValueError('Positive protection requires missing supervision')
    if a.out.exists() or a.audit.exists() or a.steps<1:raise ValueError('Invalid experiment or existing output')
    raw={n:getattr(a,n).read_bytes() for n in ('base','bundle','kit')};spec,payload=decode(raw['base']);v=spec['v95'];w=v['choice_gate']['rank_weights'];topk=v['choice_gate']['rerank_top_k'];assert topk==14
    kit=kit_rows(json.loads(raw['kit']));bundle=json.loads(raw['bundle']);rng=np.random.default_rng(104);torch.manual_seed(104);torch.set_num_threads(4);device=torch.device('cuda')
    if not torch.cuda.is_available():raise RuntimeError('CUDA unavailable')
    held_texts={key(s) for r in kit['holdout'] for s in [r['query'],*r['candidates']]}
    train=[];excluded=0
    for name in POOLS:
        pool=bundle['choice_pools'][name];labels=[c['label'] for c in pool['candidates']];queries=pool['queries'];sample=rng.choice(len(queries),min(500,len(queries)),replace=False)
        for idx in sample:
            q=queries[int(idx)];field='paraphrase' if int(idx)%2 else 'primary';cs=[c[field] for c in pool['candidates']]
            if held_texts.intersection(key(s) for s in [q['text'],*cs]):excluded+=1;continue
            train.append(dict(id=f'{name}:{idx}',family=name,query=q['text'],candidates=cs,gold=labels.index(q['label']),source='intent'))
    for row in kit['train']:
        if held_texts.intersection(key(s) for s in [row['query'],*row['candidates']]):excluded+=1;continue
        train.append(row)
    if a.missing_supervision:
        train.extend([missing_intent_group(r) for r in train if r['source']=='intent'])
    held=kit['holdout'];assert train and held
    cache=a.bundle.resolve().parent;tok=v96.UnigramViterbiFast(cache/'v9_5_sp_vocab_24576.json');net,_,_=v98.load_alrsr1_into_net(a.base,np.load(cache/'v9_5_e5_subword_init.npz')['emb_24576'].astype(np.float32),device);net.eval()
    texts=list(dict.fromkeys(s for r in train+held for s in [r['query'],*r['candidates']]));lookup={s:i for i,s in enumerate(texts)};enc=[tok.encode_wrapped(s) for s in texts]
    x,sv,tv,mask=v98.precompute_stage1_cache(net,torch.tensor([e[0] for e in enc],device=device),torch.tensor([e[1] for e in enc]),batch_size=128)
    centered=F.normalize(sv-torch.tensor(v['v96']['sent_mean'],device=device),dim=-1);del sv
    @torch.no_grad()
    def prepare(rows):
        groups=[];missing=0
        for r in rows:
            q=lookup[r['query']];cs=torch.tensor([lookup[c] for c in r['candidates']],device=device);qi=torch.full_like(cs,q);m1,m2=v96.maxsim_matrix(tv[qi].float(),mask[qi],tv[cs].float(),mask[cs]);fast=w[0]*(centered[cs]@centered[q])+w[1]*m1+w[2]*m2
            # Candidate identity is only for stable tie-breaking; never use
            # gold to insert an absent item into the deployed shortlist.
            order=fast.argsort(descending=True,stable=True)[:topk];g=(order==r['gold']).nonzero();n=len(order)
            if not len(g) and r['gold']!=-1:missing+=1;continue
            gold=int(g[0]) if len(g) else -1;pad=topk-n;selected=cs[order];groups.append((q,F.pad(selected,(0,pad),value=q),F.pad(fast[order],(0,pad)),torch.arange(topk,device=device)<n,gold,r['source']))
        if not groups:raise ValueError('Empty shortlist inventory')
        return (torch.tensor([r[0] for r in groups],device=device),torch.stack([r[1] for r in groups]),torch.stack([r[2] for r in groups]),torch.stack([r[3] for r in groups]),torch.tensor([r[4] for r in groups],device=device),[r[5] for r in groups],missing)
    tr,ht=prepare(train),prepare(held);del tv,centered
    for p0 in net.parameters():p0.requires_grad_(False)
    mods=[net.xa_proj,net.esim_lin,net.cross_hidden_lin,net.head_choice];params=[p0 for m in mods for p0 in m.parameters()]
    if a.missing_supervision:params.extend(net.head_pair_app.parameters())
    for p0 in params:p0.requires_grad_(True)
    anchors=[p0.detach().clone() for p0 in params]
    def infer(data,ids):
        q,c,fast,valid,gold,_,_=data;q=q[ids];c=c[ids];b=len(q);qi=q[:,None].expand(-1,topk).reshape(-1);ci=c.reshape(-1);qa=net.xa_proj(x[qi].float())*mask[qi].float().unsqueeze(-1);ca=net.xa_proj(x[ci].float())*mask[ci].float().unsqueeze(-1);ch,app,_,_=net.cross_attend_batch(qa,mask[qi],ca,mask[ci]);ch=ch.reshape(b,topk);app=app.reshape(b,topk);valid=valid[ids];return combined_rank(fast[ids],ch,app,valid,w),app,valid,gold[ids],ch
    @torch.no_grad()
    def capture(data):
        zs=[];apps=[];cross=[]
        for idx in torch.arange(len(data[0]),device=device).split(12):
            z,app,_,_,ch=infer(data,idx);zs.append(z);apps.append(app);cross.append(ch)
        return torch.cat(zs),torch.cat(apps),torch.cat(cross)
    def metrics(data,z):
        pred=z.argmax(-1);correct=(pred==data[4]).cpu().tolist();present=[s!='missing' for s in data[5]];return dict(questions=sum(present)+data[-1],shortlist_gold_present=sum(present),correct=sum(correct),by_source={s:{'count':sum(x==s for x in data[5]),'correct':sum(ok and x==s for x,ok in zip(data[5],correct))} for s in sorted(set(data[5])) if s!='missing'})
    def app_metrics(data,z,app):
        floor=v['v96']['min_pair_app_floor'];valid=data[3];gold=data[4];intent=torch.tensor([s=='intent' for s in data[5]],device=device);absent=gold==-1
        pos=app[intent].gather(1,gold[intent,None]).sigmoid().flatten();neg=app[absent].masked_fill(~valid[absent],-1e4).sigmoid().max(-1).values;winner=app[absent].gather(1,z[absent].argmax(-1,keepdim=True)).sigmoid().flatten()
        return dict(intent_gold_count=len(pos),intent_gold_above_app_floor=int((pos>=floor).sum()),missing_count=len(neg),missing_any_above_app_floor=int((neg>=floor).sum()),missing_winner_above_app_floor=int((winner>=floor).sum()),app_floor=floor,diagnostic_only=True)
    bz,ba,bc=capture(tr);hz,_,_=capture(ht);before={'train':metrics(tr,bz),'holdout':metrics(ht,hz)};print('before',before,flush=True)
    pools={s:np.array([i for i,x in enumerate(tr[5]) if x==s]) for s in (('kit','intent','missing') if a.missing_supervision else ('kit','intent'))};assert all(len(x) for x in pools.values())
    if a.missing_supervision:before['applicability_train']=app_metrics(tr,bz,ba)
    opt=torch.optim.AdamW(params,lr=8e-5,weight_decay=0.)
    for step in range(a.steps):
        idx=torch.tensor(np.concatenate([rng.choice(pools[s],6,replace=False) for s in pools]),device=device);z,app,valid,gold,ch=infer(tr,idx);old=bz[idx];is_intent=torch.tensor([tr[5][int(i)]=='intent' for i in idx.cpu().tolist()],device=device)
        # Preserve original rank distribution and pair applicability on the
        # ordinary intent training replay; correct repaired task labels directly.
        positive=gold>=0;ce=F.cross_entropy(z[positive]/.22,gold[positive]);kl=F.kl_div(F.log_softmax(z[is_intent]/.22,dim=-1),F.softmax(old[is_intent]/.22,dim=-1),reduction='batchmean');anchor=sum((p0-p1).square().sum() for p0,p1 in zip(params,anchors))
        if a.missing_supervision:
            # Learn applicability from verified single-label training pools;
            # retain legacy scores on the context-incomplete Kit observations.
            is_kit=positive&~is_intent;app_loss=((app[is_kit]-ba[idx][is_kit]).square()*valid[is_kit]).sum()/valid[is_kit].sum();sup=applicability_loss(app,valid,gold,is_intent,~positive);loss=ce+2*kl+.5*app_loss+.5*sup+.02*anchor
        else:
            app_loss=((app-ba[idx]).square()*valid).sum()/valid.sum();loss=ce+2*kl+.5*app_loss+.02*anchor
        if a.protect_positive:loss=loss+2.*positive_retention_loss(app,ch,ba[idx],bc[idx],gold,is_intent)
        opt.zero_grad();loss.backward();torch.nn.utils.clip_grad_norm_(params,1.,error_if_nonfinite=True);opt.step()
        if (step+1)%100==0 or step+1==a.steps:print('step',step+1,'loss',float(loss.detach()),flush=True)
    with torch.no_grad():
        for mod,wn,bn in [(net.xa_proj,'xa_proj','xa_bias'),(net.esim_lin,'esim_w','esim_b'),(net.cross_hidden_lin,'cross_hidden_w','cross_hidden_b')]:
            v[wn]=v96.qmat_dict(mod.weight.detach().cpu().float().numpy());v[bn]=mod.bias.detach().cpu().float().tolist();mod.weight.copy_(torch.from_numpy(v98._dequant_qmat(v[wn])).to(device))
        v['w_cross_choice']=net.head_choice.weight.detach().cpu().flatten().tolist();v['b_cross_choice']=float(net.head_choice.bias.detach().cpu().item())
        if a.missing_supervision:
            v['v96']['w_pair_app']=net.head_pair_app.weight.detach().cpu().flatten().tolist();v['v96']['b_pair_app']=float(net.head_pair_app.bias.detach().cpu().item())
        z,aa,ac=capture(tr);zh,_,_=capture(ht)
    after={'train':metrics(tr,z),'holdout':metrics(ht,zh)}
    if a.missing_supervision:after['applicability_train']=app_metrics(tr,z,aa)
    v['model_tag']='v99_3_positive_retention_research' if a.protect_positive else ('v99_3_missing_applicability_research' if a.missing_supervision else 'v99_3_combined_rank_research');spec['provenance']['trained_on']='v9_9_3_protected_positive_choice' if a.protect_positive else ('v9_9_3_gold_removed_choice_applicability' if a.missing_supervision else 'v9_9_3_reconstructed_choice_combined_rank');artifact=encode(spec,payload)
    if any(sha(getattr(a,n).read_bytes())!=sha(b) for n,b in raw.items()):raise ValueError('Inputs changed')
    with a.out.open('xb') as f:f.write(artifact)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256={n:sha(b) for n,b in raw.items()},artifact=a.out.as_posix(),artifact_sha256=sha(artifact),train_rows=len(train),holdout_rows=len(held),excluded_shared_held_text=excluded,train_inventory_sha256=fingerprint(train),holdout_inventory_sha256=fingerprint(held),steps=a.steps,device='cuda',before=before,after_quantized=after,limitations=['Reconstructed Kit observation alone may omit task instructions or context; this is a narrow supervised experiment.','PyTorch shortlist approximates Rust ranking without structural negation penalty; actual Rust evaluation required.','Shared encoder and acceptance operating points unchanged; Choice cross representation and head changed, so applicability output may drift despite frozen head and replay.','Holdout families are within legacy development data, not independent qualification.'])
    if a.missing_supervision:
        report.update(missing_supervision=True,missing_training_rows=sum(r['source']=='missing' for r in train),trainer_sha256=sha(Path(__file__).read_bytes()))
        report['limitations'][2]='Choice cross representation and applicability head both change; shared encoder and acceptance operating points stay frozen.'
        report['limitations'].append('Gold-removed single-label intent pools are derived training examples, not independent out-of-scope labels. Applicability-floor diagnostics do not measure the complete acceptance gate.')
    if a.protect_positive:
        intent=torch.tensor([s=='intent' for s in tr[5]],device=device);gold=tr[4];floor=v['v96']['min_pair_app_floor']
        def take(x):return x[intent].gather(1,gold[intent,None]).flatten()
        old,new=take(ba).sigmoid()>=floor,take(aa).sigmoid()>=floor
        report.update(positive_retention=True,positive_retention_weight=2.,positive_floor_transitions={'preserved':int((old&new).sum()),'lost':int((old&~new).sum()),'recovered':int((~old&new).sum()),'still_below':int((~old&~new).sum())},gold_cross_logit_mae=float((take(bc)-take(ac)).abs().mean()))
        report['limitations'].append('Fixed positive-retention weight is experimental; preserves training-only absolute gold logits, not the entire frozen acceptance feature vector. No benchmark-guided coefficient search.')
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print('after',after,'candidate',report['artifact_sha256'],flush=True)


if __name__=='__main__':main()
