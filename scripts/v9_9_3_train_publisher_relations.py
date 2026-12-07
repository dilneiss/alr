#!/usr/bin/env python3
"""C65: train on the exact C64 publisher protocol, after external admission.

Fixture mode is a tensor-level integration test, never publisher supervision.
No weights, source text, or serving artifacts are exported in either mode.
"""
import argparse
import collections
import json
from pathlib import Path

import torch

from v9_9_3_admit_publisher_protocol import admit
from v9_9_3_prepare_publisher_protocol import (AUDIT, LOCAL, ROOT, PARTITIONS,
    load_source, split_components, registry_pins)
from v9_9_3_relation_review_contract import encoded, is_digest, require, sha
from v9_9_3_reconstruct_kit_choice import fingerprint
from v9_9_3_build_evidence import source_snapshot
from v9_9_3_train_joint_relations import AUX, BASE_SHA, RELATIONS, JointHead, capture, targets
from v9_9_3_train_group_relations import eligible, predict, train_trials, SCALES, STEPS


def natural_groups(rows):
    by_group=collections.defaultdict(list)
    for i,r in enumerate(rows):by_group[r['group']].append(i)
    require(by_group and all(len(g)==3 and {rows[i]['relation'] for i in g}==set(RELATIONS) for g in by_group.values()),'Incomplete publisher three-way group')
    return torch.tensor(list(by_group.values()),dtype=torch.long)


def publisher_rows(payload_raw,audit_raw,protocol_raw):
    import json
    p=load_source(payload_raw,audit_raw);parts=split_components(p);protocol=json.loads(protocol_raw)
    require(protocol['auxiliary_supervision']=='all_masked' and protocol['holdout_preserved'] is True,'Invalid frozen protocol')
    for s,rr in parts.items():
        require([r['id'] for r in rr]==protocol['parts'][s] and fingerprint(rr)==protocol['partition_sha256'][s],'Frozen partition mismatch')
    return {s:[dict(id=r['id'],family=r['family'],group=r['group'],language=r['language'],premise=r['premise'],hypothesis=r['hypothesis'],relation=r['annotated_relation'],aux=dict.fromkeys(AUX)) for r in rr] for s,rr in parts.items()}


def metrics(rows,baseline,logits):
    y,_=targets(rows);old=baseline.argmax(-1);new=logits.argmax(-1);g=natural_groups(rows)
    oc=(old==y);nc=(new==y);og=oc[g].all(-1);ng=nc[g].all(-1)
    return dict(rows=len(rows),correct=int(nc.sum()),baseline_correct=int(oc.sum()),recovered=int((~oc&nc).sum()),regressed=int((oc&~nc).sum()),new_neutral_decisive=int(((y==1)&(old==1)&(new!=1)).sum()),lost_contradictions=int(((y==2)&oc&~nc).sum()),complete_groups=int(ng.sum()),baseline_complete_groups=int(og.sum()),lost_groups=int((og&~ng).sum()),gained_groups=int((~og&ng).sum()),total_groups=len(g),by_relation={k:dict(rows=int((y==i).sum()),baseline_correct=int((oc&(y==i)).sum()),correct=int((nc&(y==i)).sum())) for i,k in enumerate(RELATIONS)})


def checked_capture(rows,result):
    used,x,b,excluded,pin=result
    # Fail closed rather than silently removing an incomplete triple or
    # making the denominator depend on model/token-budget exclusions.
    require(not excluded and [r['id'] for r in used]==[r['id'] for r in rows],'Incomplete capture; no candidate assessment')
    require(x.ndim==2 and b.shape==(len(rows),3) and x.shape[0]==len(rows) and torch.isfinite(x).all() and torch.isfinite(b).all() and (b>=0).all() and (b<=1).all() and (b.sum(-1)-1).abs().max()<1e-5,'Invalid captured tensors')
    _,aux=targets(rows);require((aux==-1).all(),'Auxiliary labels must remain masked')
    natural_groups(rows)
    return x,b,pin


def run_protocol(parts,extract,trainer=train_trials):
    require(set(parts)==set(PARTITIONS) and all(parts.values()),'Invalid partition inventory')
    all_rows=[r for s in PARTITIONS for r in parts[s]]
    require(len({r['id'] for r in all_rows})==len(all_rows),'Duplicate row IDs')
    for key in ('family','group'):
        sets=[{r[key] for r in parts[s]} for s in PARTITIONS]
        require(sum(map(len,sets))==len(set.union(*sets)),'Partition overlap: '+key)
    # Fit does not receive selection or final features or labels.
    fit=parts['fit'];x,b,fp=checked_capture(fit,extract('fit',fit));y,aux=targets(fit);g=natural_groups(fit)
    trials,mean,scale=trainer(x,b,y,aux,g);replay,m2,s2=trainer(x,b,y,aux,g)
    require(len(trials)==len(replay)>0 and torch.equal(mean,m2) and torch.equal(scale,s2) and all(m==n and set(w)==set(v) and all(torch.equal(w[k],v[k]) for k in w) for (m,w),(n,v) in zip(trials,replay)),'Training reproduction mismatch')
    selection=parts['selection'];sx,sb,sp=checked_capture(selection,extract('selection',selection));model=JointHead(x.shape[1]).eval()
    frontier=[];selected=None;best=None
    for i,(meta,state) in enumerate(trials):
        model.load_state_dict(state)
        for strength in SCALES:
            pred,_=predict(model,sx,sb,mean,scale,strength);m=metrics(selection,sb,pred);ok=eligible(m)
            row=dict(index=i,**meta,strength=strength,metrics=m,eligible=ok);frontier.append(row)
            if ok:
                key=(m['gained_groups'],m['recovered'],-strength,-i)
                if best is None or key>best:best=key;selected=row
    result=dict(capture_sha256={'fit':fp,'selection':sp},deterministic_retraining=True,frontier=frontier,selected=selected,holdout=None,holdout_accessed=False,holdout_contract_passed=False,artifact_exported=False)
    # A rejected selection must not consume the reserved report at all.
    if selected is None:return result
    held=parts['holdout'];hx,hb,hp=checked_capture(held,extract('holdout',held));model.load_state_dict(trials[selected['index']][1]);pred,_=predict(model,hx,hb,mean,scale,selected['strength']);m=metrics(held,hb,pred)
    result.update(holdout=m,holdout_accessed=True,holdout_contract_passed=eligible(m));result['capture_sha256']['holdout']=hp
    yy,_=targets(held);old=hb.argmax(-1);new=pred.argmax(-1)
    result['holdout_observations']=[dict(id=r['id'],gold=RELATIONS[int(yy[i])],baseline=RELATIONS[int(old[i])],proposed=RELATIONS[int(new[i])]) for i,r in enumerate(held)]
    return result


def fixture_parts():
    # Deliberately easy artificial tensors, no natural corpus or text. This
    # proves stage sequencing and group plumbing, not semantic ability.
    return {s:[dict(id=f'{s}:{g}:{k}',family=f'{s}:{g}',group=f'{s}:{g}',relation=k,aux=dict.fromkeys(AUX)) for g in range(6) for k in RELATIONS] for s in PARTITIONS}


def fixture_capture(part,rows):
    y,_=targets(rows);x=torch.nn.functional.one_hot(y,3).float();x=torch.cat([x,x.square(),torch.ones(len(rows),1)],dim=1)
    b=torch.tensor([.2,.2,.6]).repeat(len(rows),1)
    return rows,x,b,[],fingerprint([part,[r['id'] for r in rows],x.tolist(),b.tolist()])


def real_capture(probe,base,source,rows):
    # Bounded batches avoid large JSON and subprocess timeouts. Group loss
    # sees the concatenated full inventory, not individual capture batches.
    used=[];xs=[];bs=[];excluded=[];pins=[]
    for start in range(0,len(rows),300):
        rr,x,b,ex,pin=capture(probe,base,rows[start:start+300],source);used.extend(rr);xs.append(x);bs.append(b);excluded.extend(ex);pins.append(pin)
    return used,torch.cat(xs),torch.cat(bs),excluded,fingerprint(pins)


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--mode',choices=('fixture','publisher'),default='fixture');p.add_argument('--output',type=Path,required=True)
    for n in ('probe','base','authority','rights','receipt'):p.add_argument('--'+n,type=Path)
    p.add_argument('--authority-sha256');a=p.parse_args();require(not a.output.exists(),'Refuse overwrite')
    torch.set_num_threads(4);torch.use_deterministic_algorithms(True);source=source_snapshot();inputs={};admission=None
    if a.mode=='fixture':
        require(not any((a.probe,a.base,a.authority,a.rights,a.receipt,a.authority_sha256)),'Fixture mode does not accept publisher inputs')
        parts=fixture_parts();extract=fixture_capture
    else:
        require(all((a.probe,a.base,a.authority,a.rights,a.receipt,a.authority_sha256)),'Publisher mode blocked: external approval and receipt required')
        auth=a.authority.read_bytes();require(is_digest(a.authority_sha256) and sha(auth)==a.authority_sha256,'Untrusted external authority')
        paths=dict(payload=LOCAL/'c61-corpus.json',audit=AUDIT/'snli-import-c61.json',protocol=LOCAL/'c64-publisher-protocol.json',request=LOCAL/'c64-exclusion-request.json',local_audit=AUDIT/'publisher-protocol-c64.json',authority=a.authority,rights=a.rights,receipt=a.receipt)
        raw={k:v.read_bytes() for k,v in paths.items()};require(raw['authority']==auth,'Authority changed');pins=registry_pins(ROOT)
        admission=admit(raw['payload'],raw['audit'],raw['protocol'],raw['request'],raw['local_audit'],auth,a.authority_sha256,raw['rights'],raw['receipt'],pins)
        inputs={k:sha(v) for k,v in raw.items()};inputs['probe']=sha(a.probe.read_bytes());inputs['base']=sha(a.base.read_bytes());require(inputs['base']==BASE_SHA,'Frozen model changed')
        parts=publisher_rows(raw['payload'],raw['audit'],raw['protocol']);extract=lambda part,rows:real_capture(a.probe,a.base,source,rows)
    calls=[]
    def tracked(part,rows):calls.append(part);return extract(part,rows)
    result=run_protocol(parts,tracked)
    require(calls==(['fit','selection','holdout'] if result['holdout_accessed'] else ['fit','selection']),'Stage access order mismatch')
    if a.mode=='publisher':
        require(all(sha(paths[k].read_bytes())==inputs[k] for k in paths) and registry_pins(ROOT)==pins and sha(a.probe.read_bytes())==inputs['probe'] and sha(a.base.read_bytes())==inputs['base'],'Source or authority changed')
    require(source_snapshot()==source,'Rust source changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,mode=a.mode,external_corpus_used=a.mode=='publisher',source_snapshot_sha256=source,trainer_sha256=sha(Path(__file__).read_bytes()),input_sha256=inputs,admission=admission,inventory_sha256=fingerprint(parts),inventory_counts={k:len(v) for k,v in parts.items()},stage_access_order=calls,steps=STEPS,auxiliary_supervision='all_masked',result=result,limitations=['Fixture results measure pipeline mechanics on artificial tensors, not language or model quality.','Publisher labels describe three-way NLI groups with shared premises, not verified opposing evidence or Choice safety.','No weights exported; no independent qualification or production activation. External authority remains a trust boundary.'])
    with a.output.open('xb') as f:f.write(encoded(report))
    print(json.dumps(dict(mode=a.mode,inventory=report['inventory_counts'],trials=len(result['frontier']),eligible=sum(r['eligible'] for r in result['frontier']),selected=result['selected'],holdout=result['holdout'],stage_access_order=calls),indent=2))


if __name__=='__main__':main()
