"""Calibration-only selective fusion of frozen ASSIN2 diagnostic predictions.

The validation partition was already reported by the baseline experiment;
this replay is a development diagnostic, not independent qualification.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_fresh_baselines import check_probabilities, metrics, choose_threshold, labels
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify

WEIGHTS = (0., .25, .5, .75, 1.)
GUARDS = (0., .5, .6, .7, .8, .9)
THRESHOLDS = tuple(i / 100 for i in range(50, 100))
MIN_SUPPORT = 30
MIN_PRECISION = .90
MAX_FALSE_AFFIRM_RATE = .02


def blend(structural, lexical, weight):
    return [(1-weight)*s + weight*l for s,l in zip(structural,lexical)]


def decisions(structural, lexical, policy):
    probabilities = blend(structural, lexical, policy['weight'])
    result = []
    for s,p in zip(structural,probabilities):
        if p >= .5:
            result.append(1 if policy['positive'] is not None and p >= policy['positive'] and s >= policy['guard'] else None)
        else:
            result.append(0 if policy['negative'] is not None and 1-p >= policy['negative'] else None)
    return result


def summarize(y, predicted):
    if len(y) != len(predicted) or not y or any(v not in (0,1) for v in y) or any(v not in (0,1,None) for v in predicted):
        raise ValueError('invalid decision inventory')
    tp = sum(a==1 and b==1 for a,b in zip(y,predicted))
    fp = sum(a==0 and b==1 for a,b in zip(y,predicted))
    tn = sum(a==0 and b==0 for a,b in zip(y,predicted))
    fn = sum(a==1 and b==0 for a,b in zip(y,predicted))
    n = len(y); negatives = y.count(0); positives = y.count(1)
    accepted = tp+fp+tn+fn
    return dict(rows=n, accepted=accepted, correct_accepted=tp+tn, true_affirm=tp, false_affirm=fp,
                true_negative=tn, false_negative=fn, coverage=accepted/n, correct_resolution=(tp+tn)/n,
                selective_accuracy=(tp+tn)/accepted if accepted else None,
                affirm_precision=tp/(tp+fp) if tp+fp else None,
                negative_precision=tn/(tn+fn) if tn+fn else None,
                false_affirm_rate=fp/negatives if negatives else None,
                entailment_recall=tp/positives if positives else None)


def select(y, structural, lexical, *, weights=WEIGHTS, guards=GUARDS):
    check_probabilities(y, structural); check_probabilities(y, lexical)
    if set(y) != {0,1}:
        raise ValueError('both calibration classes required')
    candidates = []
    for weight in weights:
        probabilities = blend(structural, lexical, weight)
        negative = choose_threshold(y, probabilities, False)['threshold']
        if negative is None:
            continue
        for guard in guards:
            for positive in THRESHOLDS:
                policy = dict(weight=weight, guard=guard, positive=positive, negative=negative)
                m = summarize(y, decisions(structural,lexical,policy))
                if (m['true_affirm']+m['false_affirm'] >= MIN_SUPPORT and m['true_negative']+m['false_negative'] >= MIN_SUPPORT
                    and m['affirm_precision'] >= MIN_PRECISION and m['negative_precision'] >= MIN_PRECISION
                    and m['false_affirm_rate'] <= MAX_FALSE_AFFIRM_RATE):
                    candidates.append((policy,m))
    if not candidates:
        return None, None, 0
    policy,m = max(candidates,key=lambda item:(item[1]['correct_accepted'], -item[1]['false_affirm'], item[1]['accepted'], -item[0]['weight'], -item[0]['guard'], -item[0]['positive']))
    return policy,m,len(candidates)


def run(root, baseline_path, work):
    baseline_bytes = baseline_path.read_bytes()
    baseline = json.loads(baseline_bytes)
    verified = verify(root)
    if baseline['source_manifest_sha256'] != verified['manifest_sha256'] or baseline['formal_qualification'] or baseline['runtime_artifact']:
        raise ValueError('baseline identity mismatch')
    dev = root / 'data/datasets/dev_export' / VERSION
    model_path = work/'models.joblib'
    if sha(model_path.read_bytes()) != baseline['model_sha256']:
        raise ValueError('model digest mismatch')
    captures, pins = {}, {}
    for name in ('structural_pair','lexical_pair'):
        path = work/f'{name}.json'; raw = path.read_bytes(); pins[name] = sha(raw)
        if pins[name] != baseline['models'][name]['prediction_sha256']:
            raise ValueError('prediction digest mismatch')
        captures[name] = json.loads(raw)
    def partition(role):
        raw = (dev/f'{role}.jsonl').read_bytes()
        if sha(raw) != baseline['partition_sha256'][role]:
            raise ValueError('dataset digest mismatch')
        y = labels([json.loads(line) for line in raw.splitlines() if line.strip()])
        probs = []
        for name,capture in captures.items():
            block = capture[role]
            if block['labels'] != y:
                raise ValueError('row label order mismatch')
            p = block['probabilities']; check_probabilities(y,p)
            prior = baseline['models'][name]
            if metrics(y,p,prior['positive_calibration']['threshold'],prior['negative_calibration']['threshold']) != prior[role]:
                raise ValueError('baseline metric mismatch')
            probs.append(p)
        return y,*probs
    cal = partition('calibration')
    policy, calibration, feasible = select(*cal)
    controls = {name: select(*cal, weights=weights, guards=(0.,)) for name,weights in
                (('structural_without_guard',(0.,)),('lexical_without_guard',(1.,)),('blend_without_guard',WEIGHTS))}
    # Selection is complete before obtaining validation predictions for scoring.
    val = partition('validation')
    validation = summarize(val[0],decisions(val[1],val[2],policy)) if policy is not None else None
    ablations = {name: dict(selected_policy=p, calibration=c, feasible_calibration_policies=n,
                            validation=summarize(val[0],decisions(val[1],val[2],p)) if p is not None else None)
                 for name,(p,c,n) in controls.items()}
    if verify(root) != verified or sha(baseline_path.read_bytes()) != sha(baseline_bytes) or sha(model_path.read_bytes()) != baseline['model_sha256'] or any(sha((work/f'{n}.json').read_bytes())!=d for n,d in pins.items()):
        raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                reused_validation=True,runtime_artifact=False,baseline_sha256=sha(baseline_bytes),model_sha256=baseline['model_sha256'],
                prediction_sha256=pins,partition_sha256=baseline['partition_sha256'],source_manifest_sha256=verified['manifest_sha256'],
                script_sha256=sha(Path(__file__).read_bytes()),policy_grid=dict(weights=WEIGHTS,guards=GUARDS,thresholds=THRESHOLDS,
                min_support=MIN_SUPPORT,min_precision=MIN_PRECISION,max_false_affirm_rate=MAX_FALSE_AFFIRM_RATE),
                feasible_calibration_policies=feasible,selected_policy=policy,calibration=calibration,validation=validation,ablations=ablations,
                validation_meets_diagnostic_constraints=bool(validation and validation['false_affirm_rate']<=MAX_FALSE_AFFIRM_RATE and validation['true_affirm']+validation['false_affirm']>=MIN_SUPPORT and validation['true_negative']+validation['false_negative']>=MIN_SUPPORT and validation['affirm_precision']>=MIN_PRECISION and validation['negative_precision']>=MIN_PRECISION),
                limitations=['Binary None is not contradiction or operational OOD','Calibration grid search uses empirical rates, not confidence guarantees','Previously reported validation is diagnostic only; no runtime integration'])


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('baseline','work','out'):
        parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists():
        parser.error('report exists')
    report=run(ROOT,args.baseline,args.work)
    with args.out.open('x',encoding='utf-8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False); stream.write('\n')
    print(json.dumps({k:report[k] for k in ('selected_policy','calibration','validation','validation_meets_diagnostic_constraints','feasible_calibration_policies')}))
