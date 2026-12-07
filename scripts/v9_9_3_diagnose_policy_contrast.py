#!/usr/bin/env python3
"""Audit matched true/false/unknown policy pairs from the frozen C54 capture."""
import argparse
import collections
import json
from pathlib import Path

from v9_9_3_train_policy_contrast import partition
from v9_9_3_build_factual_specialist import decode
from v9_9_3_diagnose_projection_ceiling import upper_bound, sigmoid
from v9_9_3_train_intent_projection import sha
from v9_9_3_reconstruct_kit_choice import fingerprint


def diagnose(groups, capture, spec):
    if [r['id'] for rows in groups.values() for r in rows] != [r['id'] for r in capture['rows']]:
        raise ValueError('Capture row mismatch')
    obs={r['id']:r for r in capture['rows']};floor=spec['v96']['min_pair_app_floor'];result={}
    for split,rows in groups.items():
        counts=collections.Counter(); values=collections.defaultdict(list); matched={}
        for r in rows:
            if r['source']!='policy':continue
            o=obs[r['id']];pairs=sorted(o['pairs'],key=lambda x:x['label']);counts['groups']+=1
            if r['gold']>=0:
                g=r['gold'];counts['unique']+=1;counts['unique_top1_correct']+=int(o['winner'])==g
                counts['unique_gold_floor_pass']+=sigmoid(pairs[g]['app'])>=floor
                counts['unique_oracle_possible']+=upper_bound(pairs,g,spec)['possible']
                counts['unique_correct_accepted']+=o['accepted'] and int(o['winner'])==g
            else:counts['nonunique_accepted']+=o['accepted']
            _,family,x,y,variant=r['id'].split(':');x,y,variant=int(x),int(y),int(variant)
            for j,pair in enumerate(pairs):
                state=r['pair_labels'][j];values[str(state)].append(pair['app']);counts['pair_'+str(state)+'_above_floor']+=sigmoid(pair['app'])>=floor
                slot=j if variant==0 else 1-j;other=y if slot==0 else x
                matched.setdefault((family,slot,other,variant),{})[state]=pair['app']
        for a in matched.values():
            if set(a)!={-1,0,1}:raise ValueError('Incomplete matched contrast')
            counts['matched_comparisons']+=1;counts['true_app_gt_false']+=a[1]>a[0];counts['true_app_gt_unknown']+=a[1]>a[-1]
        result[split]={'counts':dict(counts),'mean_pair_app_logit':{k:sum(a)/len(a) for k,a in values.items()},'pair_counts':{k:len(a) for k,a in values.items()}}
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','bundle','kit','policy','training','capture','out'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();raw={n:getattr(a,n).read_bytes() for n in ('base','bundle','kit','policy')};tr=a.training.read_bytes();cap=a.capture.read_bytes();t=json.loads(tr)
    if any(sha(b)!=t['input_sha256'][k] for k,b in raw.items()) or sha(cap)!=t['base_capture_sha256']:raise ValueError('Input binding mismatch')
    groups=partition(json.loads(raw['bundle']),json.loads(raw['kit']),json.loads(raw['policy'])['groups'])
    if fingerprint(groups)!=t['inventory_sha256']:raise ValueError('Inventory mismatch')
    result=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_report_sha256=sha(tr),base_capture_sha256=sha(cap),
                partitions=diagnose(groups,json.loads(cap),decode(raw['base'])[0]['v95']),
                limitations=['Each synthetic logical case has two order variants, not independent examples. Matched comparisons keep the other predicate and order fixed.','Only frozen baseline is diagnosed; no rejected specialist is evaluated on the outer partition.'])
    with a.out.open('x',encoding='utf8') as f:json.dump(result,f,indent=2);f.write('\n')


if __name__=='__main__':main()
