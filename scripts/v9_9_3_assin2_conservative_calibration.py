"""Calibration-only sensitivity study with conservative empirical FAR margins.

Wilson endpoints are heuristic selection penalties here, not confidence
guarantees: grouped observations and grid search violate simple IID inference.
The validation partition has prior exposure and cannot qualify the model.
"""
import argparse
import json
import math
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_fresh_baselines import check_probabilities
from v9_9_3_assin2_selective_fusion import WEIGHTS, GUARDS, THRESHOLDS, MIN_SUPPORT, MIN_PRECISION, MAX_FALSE_AFFIRM_RATE, blend, decisions, summarize
from v9_9_3_assin2_relation_interactions import meets, paired, verify_report as verify_interactions
from v9_9_3_verify_paired_benchmark import strict_json

Z = 1.6448536269514722
METHODS = ('far_margin','far_and_precision_margins')
HEADS = ('structural','nonlinear')


def wilson(successes, total):
    if type(total) is not int or type(successes) is not int or not 0<=successes<=total or total==0:
        raise ValueError('invalid binomial inventory')
    p=successes/total; z2=Z*Z; den=1+z2/total
    center=(p+z2/(2*total))/den
    width=Z*math.sqrt(p*(1-p)/total+z2/(4*total*total))/den
    return max(0.,center-width),min(1.,center+width)


def select_conservative(y,head,lexical,method):
    if method not in METHODS:raise ValueError('unknown calibration method')
    check_probabilities(y,head);check_probabilities(y,lexical)
    negatives=y.count(0)
    if not 0<negatives<len(y):raise ValueError('both calibration classes required')
    candidates=[]
    precision_margin=method=='far_and_precision_margins'
    def precise(correct,n):
        return n>=MIN_SUPPORT and (wilson(correct,n)[0] if precision_margin else correct/n)>=MIN_PRECISION
    # Separate positive and negative decisions: the lowest admissible negative
    # threshold maximizes correct accepted negatives for this blend.
    for weight in WEIGHTS:
        probs=blend(head,lexical,weight)
        negative=None
        for threshold in THRESHOLDS:
            ys=[t for t,p in zip(y,probs) if p<.5 and 1-p>=threshold]
            if precise(ys.count(0),len(ys)):
                negative=threshold;break
        if negative is None:continue
        for guard in GUARDS:
            for positive in THRESHOLDS:
                ys=[t for t,p,s in zip(y,probs,head) if p>=positive and s>=guard]
                if not precise(ys.count(1),len(ys)):continue
                if wilson(ys.count(0),negatives)[1]>MAX_FALSE_AFFIRM_RATE:continue
                policy=dict(weight=weight,guard=guard,positive=positive,negative=negative)
                m=summarize(y,decisions(head,lexical,policy))
                if not meets(m):raise ValueError('selection violates base constraints')
                candidates.append((policy,m))
    if not candidates:return None,None,0
    policy,m=max(candidates,key=lambda item:(item[1]['correct_accepted'],-item[1]['false_affirm'],item[1]['accepted'],-item[0]['weight'],-item[0]['guard'],-item[0]['positive']))
    return policy,m,len(candidates)


def build(prior_raw):
    prior=strict_json(prior_raw);cal=prior['roles']['calibration'];val=prior['roles']['validation']
    # Freeze all policies using calibration only. Never select a winner using
    # validation. Both heads and both margin variants are reported.
    fitted={(head,method):select_conservative(cal['labels'],cal[head],cal['lexical'],method) for head in HEADS for method in METHODS}
    runs={}
    for head in HEADS:
        runs[head]={}
        for method in METHODS:
            policy,calibration,feasible=fitted[(head,method)]
            if policy is None:
                runs[head][method]=dict(policy=None,calibration=None,feasible=0,validation=None,paired=None,diagnostic_improvement=False)
                continue
            y=val['labels'];old=decisions(val['structural'],val['lexical'],prior['baseline_policy']);new=decisions(val[head],val['lexical'],policy)
            validation=summarize(y,new)
            runs[head][method]=dict(policy=policy,calibration=calibration,feasible=feasible,validation=validation,
                paired=paired(y,old,new),calibration_far_margin=wilson(calibration['false_affirm'],cal['labels'].count(0))[1],
                calibration_positive_precision_lower=wilson(calibration['true_affirm'],calibration['true_affirm']+calibration['false_affirm'])[0],
                calibration_negative_precision_lower=wilson(calibration['true_negative'],calibration['true_negative']+calibration['false_negative'])[0],
                diagnostic_improvement=meets(validation) and validation['correct_accepted']>val['baseline']['correct_accepted'])
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                prior_report_sha256=sha(prior_raw),script_sha256=sha(Path(__file__).read_bytes()),z=Z,methods=METHODS,heads=HEADS,
                selection='calibration-only; report every prespecified method; no validation winner selection',
                limitation='Wilson endpoints are heuristic margins; no confidence guarantee under grouped dependence or grid selection',
                baseline=val['baseline'],runs=runs)


def verify_report(raw,prior_raw):
    observed=strict_json(raw);expected=build(prior_raw)
    # The script digest records the original execution, independent of current
    # platform line endings. Every numeric result is reconstructed.
    digest=observed.get('script_sha256')
    if not isinstance(digest,str) or len(digest)!=64 or any(c not in '0123456789abcdef' for c in digest):raise ValueError('invalid digest')
    expected['script_sha256']=digest
    expected=strict_json(json.dumps(expected,allow_nan=False).encode())
    if observed!=expected or any(observed.get(k) is not expected[k] for k in ('development_only','formal_qualification','promotion_eligible','runtime_artifact','reused_validation')):
        raise ValueError('calibration evidence mismatch')
    return observed['runs']


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--out',type=Path);parser.add_argument('--verify-report',type=Path)
    args=parser.parse_args();audit=ROOT/'data/audit/v9/v9.9.3';prior=(audit/'assin2-relation-interactions-v1.json').read_bytes()
    verify_interactions(prior,(audit/'assin2-fresh-baselines-v1.json').read_bytes(),(audit/'assin2-selective-fusion-v1.json').read_bytes())
    if args.verify_report:
        if args.out:parser.error('verification requires only --verify-report')
        print(json.dumps(verify_report(args.verify_report.read_bytes(),prior)));raise SystemExit(0)
    if not args.out or args.out.exists():parser.error('new output required')
    report=build(prior);raw=(json.dumps(report,indent=2,sort_keys=True,allow_nan=False)+'\n').encode('utf8')
    with args.out.open('xb') as f:f.write(raw)
    print(json.dumps(report['runs']))
