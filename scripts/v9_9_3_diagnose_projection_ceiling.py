#!/usr/bin/env python3
"""Bound correct acceptance under a frozen Choice pair representation.

For each labelled development group, allow the gold candidate to win, any
other candidate to be runner-up, and the probability-derived feature to range
over its entire mathematical interval. This relaxed oracle is an upper bound,
not an achievable ranking or a qualification metric.
"""
import argparse
import json
import math
from pathlib import Path

from v9_9_3_build_factual_specialist import decode
from v9_9_3_train_choice_projection import make_groups
from v9_9_3_train_intent_projection import sha
from v9_9_3_reconstruct_kit_choice import fingerprint


def sigmoid(x):
    return 1/(1+math.exp(-x)) if x>=0 else math.exp(x)/(1+math.exp(x))


def upper_bound(pairs, gold, spec):
    gate, ext = spec['choice_gate'], spec['v96']
    c = pairs[gold]; k = len(pairs); app = sigmoid(c['app'])
    floor = app>=ext['min_pair_app_floor'] and (c['cc']>=ext['min_cos_centered_floor'] or c['mq']>=gate['min_cos_floor']+.1) and c['neg']<.5
    mean = sum(p['cc'] for p in pairs)/k
    std = max(.04, math.sqrt(sum((p['cc']-mean)**2 for p in pairs)/k))
    z = min(6,max(-2,(c['cc']-mean)/std))*(k-1)/(k+2)
    w = ext['accept_weights_v96']; a = ext['platt_a_v96']
    excess = min(1,math.log(k)/5.5) if a*w[6]>0 else 0.
    def prob(r):
        f = [c['cc'],c['cos'],c['mq'],c['mc'],app,sigmoid(c['cross']),excess,max(0,c['cc']-r['cc']),z,
             min(1,max(-.5,app-sigmoid(r['app']))),min(1,max(-1,c['ent']-c['con'])),c['neg']]
        return sigmoid(a*(ext['accept_bias_v96']+sum(x*y for x,y in zip(w,f)))+ext['platt_b_v96'])
    p = max(prob(r) for i,r in enumerate(pairs) if i!=gold)
    return dict(floor_pass=floor,max_p_accept=p,possible=floor and p>=ext['accept_threshold_v96'])


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','kit','capture','training','output'):
        parser.add_argument('--'+n,type=Path,required=True)
    a=parser.parse_args(); raw={n:getattr(a,n).read_bytes() for n in ('base','bundle','kit','capture','training')}
    report=json.loads(raw['training']); capture=json.loads(raw['capture']); spec=decode(raw['base'])[0]['v95']
    if any(sha(raw[n])!=report['input_sha256'][n] for n in ('base','bundle','kit')) or sha(raw['capture'])!=report['base_capture_sha256'] or capture['artifact_sha256']!=sha(raw['base']):
        raise ValueError('Input identity mismatch')
    groups=make_groups(json.loads(raw['bundle']),json.loads(raw['kit']),128); rows=groups['train']+groups['holdout']
    if fingerprint(groups)!=report['inventory_sha256'] or [r['id'] for r in rows]!=[r['id'] for r in capture['rows']]: raise ValueError('Inventory mismatch')
    observations=[]; summary={}
    for split, start, end in [('train',0,len(groups['train'])),('holdout',len(groups['train']),len(rows))]:
        for source in ('intent','kit'):
            subset=[]
            for row,obs in zip(rows[start:end],capture['rows'][start:end]):
                if row['source']!=source: continue
                pairs=sorted(obs['pairs'],key=lambda x:x['label']); b=upper_bound(pairs,row['gold'],spec)
                item=dict(id=row['id'],split=split,source=source,correct_accepted=obs['accepted'] and int(obs['winner'])==row['gold'],**b)
                if item['correct_accepted'] and not item['possible']: raise ValueError('Upper bound violated by actual decision')
                subset.append(item); observations.append(item)
            summary[split+':'+source]=dict(rows=len(subset),correct_accepted=sum(r['correct_accepted'] for r in subset),floor_blocked=sum(not r['floor_pass'] for r in subset),gate_blocked_after_floor=sum(r['floor_pass'] and not r['possible'] for r in subset),oracle_possible=sum(r['possible'] for r in subset))
    result=dict(development_only=True,formal_qualification=False,promotion_eligible=False,input_sha256={k:sha(v) for k,v in raw.items()},summary=summary,observations=observations,limitations=['Relaxed necessary bound only: ignores feasibility of simultaneous rank and probability, duplicate ambiguity, and actual shortlist membership.','Frozen pair features and acceptance policy, original model, legacy development groups only.'])
    with a.output.open('x',encoding='utf8') as f: json.dump(result,f,indent=2);f.write('\n')
    print(json.dumps(summary,indent=2))


if __name__=='__main__': main()
