#!/usr/bin/env python3
"""Evaluate frozen C29 heads using captured Score windows; never fit on gold."""
import argparse
import json
from pathlib import Path

import torch

from v9_9_3_train_ordinal_specialist import OrdinalHead,checked_features,probabilities,metrics,summarize,digest


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('training','windows','control','output'):p.add_argument('--'+name,type=Path,required=True)
    a=p.parse_args()
    if a.output.exists():raise ValueError('Refusing overwrite')
    t,w,c=[json.loads(f.read_bytes()) for f in (a.training,a.windows,a.control)]
    if not t['development_only'] or t['formal_qualification'] or not w['diagnostic_only'] or w['formal_qualification'] or t['input_sha256']['base']!=w['candidate_sha256'] or t['input_sha256']['probe']!=w['probe_sha256'] or w['control_sha256']!=digest(a.control.read_bytes()) or w['summary']['baseline_replay_mismatches']!=0:raise ValueError('Research binding mismatch')
    part=c['partitions']['regression'];decisive={r['id']:set(r['decisive_evidence_ids']) for r in part['observations']['D03']};base={r['id']:r for r in part['observations']['D01'] if r['primitive']=='score'}
    if set(base)!={r['id'] for r in w['observations']} or len(base)!=len(w['observations']):raise ValueError('Inventory mismatch')
    torch.set_num_threads(2);weights=torch.tensor(t['legacy_weights']);temp=t['legacy_temp'];heads={}
    for width in (7,45):
        h=t['heads'][str(width)];net=OrdinalHead(width);net.load_state_dict({k:torch.tensor(v) for k,v in h['weights'].items()});net.eval();heads[str(width)]=(net,torch.tensor(h['mean']),torch.tensor(h['scale']))
    output={}
    with torch.no_grad():
        for name,params in heads.items():
            modes={'joined':[],'mean':[],'gold_decisive_mean':[]}
            for r in w['observations']:
                gold=base[r['id']]['gold_answer'];assert gold==r['gold'] and not r['action_authorized'];n=len(r['anchors']);assert r['anchors']==list(range(n))
                def infer(out):
                    return probabilities(checked_features(out['ordinal_pair_features'],n),*params,weights,temp) if not out['abstained'] else None
                joined=infer(r['joined']);docs=[(d['evidence_id'],infer(d['outcome'])) for d in r['documents']];valid=[v for _,v in docs if v is not None];chosen=[v for eid,v in docs if v is not None and eid in decisive[r['id']]]
                for mode,prob in [('joined',joined),('mean',torch.stack(valid).mean(0) if valid else None),('gold_decisive_mean',torch.stack(chosen).mean(0) if chosen else None)]:
                    if prob is not None:modes[mode].append(dict(id=r['id'],gold=gold,**metrics(prob,gold)))
            output[name]={mode:dict(summary=summarize(rows),observations=rows) for mode,rows in modes.items()}
    result=dict(development_only=True,formal_qualification=False,promotion_eligible=False,diagnostic_only=True,training_sha256=digest(a.training.read_bytes()),windows_sha256=digest(a.windows.read_bytes()),control_sha256=digest(a.control.read_bytes()),candidate_sha256=w['candidate_sha256'],heads=output,limitations=['No calibration or serving activation. Legacy abstentions remain excluded; coverage is counted.','Gold decisive selection is an oracle for representation diagnostics only; not used in fitting or autonomous selection.','The familiar regression suite is development-only; modal scores do not replace D01.'])
    with a.output.open('x',encoding='utf8') as f:json.dump(result,f,indent=2);f.write('\n')
    print(json.dumps({k:{m:r['summary'] for m,r in v.items()} for k,v in output.items()},indent=2))


if __name__=='__main__':main()
