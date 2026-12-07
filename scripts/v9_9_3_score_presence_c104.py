#!/usr/bin/env python3
"""C104: matched-cardinality evidence presence screening; research only.

Reuse the locked C103 selector. Fit only on the original training rubric
partition, select on calibration, and do not tune on the exposed holdout.
Negative replacements come from other rubrics, not independent OOD labels.
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.preprocessing import StandardScaler

from v9_9_3_score_budget_c103 import (
    ROOT, BUNDLE, FROZEN, capture, episodes, split_rows, clean_score_rows,
    require, sha, source_snapshot, write, key, stable,
)

FAR_LIMIT = .08
MIN_COVERAGE = .80
REGULARIZATION = (.01, .1, 1., 10.)
THRESHOLDS = tuple(i / 100 for i in range(5, 100))


def controls(positive, partition):
    result = []
    for e in positive:
        existing = {key(t) for t in e["documents"]}
        pool = sorted((r for r in partition if r["levels"] != e["levels"]
                       and key(r["text"]) not in existing),
                      key=lambda r: stable([e["id"], r["text"]]))
        require(bool(pool), "no matched distractor available")
        docs = list(e["documents"])
        docs[e["target"]] = pool[0]["text"]
        # Exactly the same number of records and position distribution.
        result.append(dict(id=e["id"]+":replacement", levels=e["levels"],
                           documents=docs, target=-1, gold=-1))
    return result


def removed(positive):
    return [dict(id=e["id"]+":removed", levels=e["levels"],
                 documents=[d for i,d in enumerate(e["documents"]) if i != e["target"]],
                 target=-1,gold=-1) for e in positive]


def entropy(prob):
    p=np.asarray(prob,dtype=float)
    require(len(p)>=2 and np.isfinite(p).all() and (p>=0).all()
            and abs(float(p.sum())-1.)<1e-6,"invalid distribution")
    return -sum(float(x)*math.log(float(x)) for x in p if x>0)/math.log(len(p))


def feature(row, selector):
    x=np.asarray(row["features"],dtype=float)
    scores=x @ np.asarray(selector["weights"]) + selector["bias"]
    s=row["research"]["selected"]
    order=row["research"]["order"]
    require(sorted(order)==list(range(len(scores))) and len(order)>=2,
            "invalid order")
    require(set(s)<=set(order) and len(s)==len(set(s)),"invalid selection")
    if not s or row["research"]["outcome"] is None:
        return None
    i=s[0]
    outcome=row["research"]["outcome"]
    # Absolute evidence properties, not labels, IDs, pool cardinality or
    # positions. The original selector stays immutable.
    a=row["documents"][i]
    selected_scores=scores[s]
    other=max(float(scores[j]) for j in order if j!=i)
    features=np.concatenate([x[i], [
        float(scores[i]), float(scores[i])-other,
        float(np.mean(selected_scores)),
        entropy(a["probabilities"]), entropy(outcome["probabilities"]),
        outcome["confidence"],outcome["evidence_strength"],
        float(not outcome["abstained"]),
        float(a["level"]==outcome["level"]),
        abs(a["score"]-outcome["score"])/max(1,len(a["probabilities"])-1),
    ]])
    require(features.shape==(16,) and np.isfinite(features).all(),"invalid presence features")
    return features


def dataset(rows, cap, selector):
    require(len(rows)==len(cap["rows"]),"capture size mismatch")
    records=[]
    for e,o in zip(rows,cap["rows"]):
        require(e["id"]==o["id"],"capture row mismatch")
        f=feature(o,selector)
        out=o["research"]["outcome"]
        retained=e["target"]>=0 and e["target"] in o["research"]["selected"]
        eligible=f is not None and out is not None and not out["abstained"]
        records.append(dict(id=e["id"],positive=e["target"]>=0,retained=retained,
                            features=f,eligible=eligible,
                            modal_correct=bool(eligible and e["target"]>=0 and out["level"]==e["gold"]),
                            exact_correct=bool(eligible and e["target"]>=0 and round(out["score"],3)==e["gold"])))
    return records


def probabilities(rows, head):
    w=np.asarray(head["weights"],dtype=float)
    result=[]
    for r in rows:
        if not r["eligible"]:
            result.append(None);continue
        z=float(r["features"]@w+head["bias"])
        require(math.isfinite(z),"nonfinite presence logit")
        result.append(1/(1+math.exp(-max(-700,min(700,z)))))
    return result


def metrics(rows, probs, threshold):
    require(len(rows)==len(probs),"prediction length mismatch")
    n=sum(r["positive"] for r in rows)
    m=len(rows)-n
    require(n>0 and m>0,"missing positive or control inventory")
    acc=[r for r,p in zip(rows,probs) if p is not None and p>=threshold]
    pos=[r for r in acc if r["positive"]]
    neg=[r for r in acc if not r["positive"]]
    retained=sum(r["retained"] for r in pos)
    correct=sum(r["modal_correct"] for r in pos)
    return dict(positive_total=n,negative_total=m,positive_accepted=len(pos),
                target_retained_accepted=retained,modal_correct=correct,
                exact_correct=sum(r["exact_correct"] for r in pos),
                negative_accepted=len(neg),coverage=len(pos)/n,
                negative_acceptance=len(neg)/m,
                selective_modal_accuracy=correct/len(pos) if pos else None,
                correct_resolution=correct/n)


def qualifies(m, min_modal):
    return (m["negative_acceptance"]<=FAR_LIMIT and m["coverage"]>=MIN_COVERAGE
            and m["modal_correct"]>=min_modal
            and m["target_retained_accepted"]==m["positive_accepted"])


def fit(train, cal, min_modal):
    usable=[r for r in train if r["features"] is not None]
    x=np.array([r["features"] for r in usable])
    y=np.array([r["retained"] for r in usable],dtype=int)
    require(len(set(y))==2,"missing fit classes")
    scaler=StandardScaler().fit(x)
    candidates=[]
    for c in REGULARIZATION:
        model=LogisticRegression(C=c,class_weight="balanced",max_iter=1000).fit(scaler.transform(x),y)
        require(model.n_iter_[0]<1000,"nonconvergent fit")
        w=model.coef_[0]/scaler.scale_
        head=dict(weights=w.tolist(),bias=float(model.intercept_[0]-w@scaler.mean_))
        probs=probabilities(cal,head)
        for t in THRESHOLDS:
            m=metrics(cal,probs,t)
            candidates.append(dict(regularization=c,threshold=t,head=head,
                                   metrics=m,passed=qualifies(m,min_modal)))
    valid=[r for r in candidates if r["passed"]]
    # A diagnostic only when the strict screen fails. No validation inference
    # is made with an unqualified threshold.
    best=max(valid,key=lambda r:(r["metrics"]["modal_correct"],
                                  -r["metrics"]["negative_accepted"],
                                  r["metrics"]["positive_accepted"],r["threshold"])) if valid else None
    safe=[r for r in candidates if r["metrics"]["negative_acceptance"]<=FAR_LIMIT]
    frontier=max(safe,key=lambda r:(r["metrics"]["modal_correct"],r["metrics"]["positive_accepted"],
                                      -r["metrics"]["negative_accepted"])) if safe else None
    coverage=[r for r in candidates if r["metrics"]["coverage"]>=MIN_COVERAGE]
    coverage_best=min(coverage,key=lambda r:(r["metrics"]["negative_accepted"],-r["metrics"]["modal_correct"])) if coverage else None
    return dict(selected=best,safe_frontier=frontier,coverage_frontier=coverage_best,
                evaluated=len(candidates),feasible=len(valid),min_modal=min_modal)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("base","probe","experiment","report","work","out"):
        p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args();base=a.base.resolve();probe=a.probe.resolve();work=a.work.resolve()
    require(not work.exists() and not a.out.exists(),"output exists")
    previous=json.loads(a.report.read_bytes());snapshot=source_snapshot()
    require(previous["source_snapshot_sha256"]==snapshot and previous["probe_sha256"]==sha(probe)
            and previous["base_sha256"]==sha(base)==FROZEN
            and previous["bundle_sha256"]==sha(ROOT/BUNDLE),"C103 identity mismatch")
    require(previous["calibration"]["selected"]["passed"] is True,"selector not locked")
    require(all(sha(a.experiment/name)==h for name,h in previous["files"].items()),"C103 file drift")
    policy=(a.experiment/previous["calibration"]["selected"]["policy"]).resolve()
    policy_sha=sha(policy); selector=json.loads(policy.read_bytes())
    rows,_,_=clean_score_rows(json.loads((ROOT/BUNDLE).read_bytes())["score_train"])
    parts,groups,shared=split_rows(rows)
    tr,ca=map(episodes,parts[:2])
    work.mkdir(parents=True)
    records={}
    for name,positive,part in (("train",tr,parts[0]),("calibration",ca,parts[1])):
        negative=controls(positive,part)
        cases=positive+negative
        cap=capture(probe,base,work,name,cases,snapshot,policy)
        records[name]=dataset(cases,cap,selector)
        print(name,len(cases),"positive",len(positive),flush=True)
    baseline=metrics(records["calibration"],[1. if r["eligible"] else None for r in records["calibration"]],.5)
    min_modal=previous["calibration"]["baseline"]["modal_correct"]
    selected=fit(records["train"],records["calibration"],min_modal)
    lock=dict(baseline=baseline,policy=selected)
    write(work/"selection-lock.json",lock)
    locked=sha(work/"selection-lock.json")
    print("calibration",json.dumps(lock),flush=True)
    evaluation=None
    if selected["selected"] is not None:
        ev=episodes(parts[2])
        # This is a reused exposed C103 holdout, not a new independent test.
        negative=controls(ev,parts[2])
        for name,cases in (("heldout-replacement",ev+negative),("heldout-removal",ev+removed(ev))):
            cap=capture(probe,base,work,name,cases,snapshot,policy)
            data=dataset(cases,cap,selector)
            chosen=selected["selected"]
            if evaluation is None:evaluation={}
            evaluation[name]=dict(baseline=metrics(data,[1. if r["eligible"] else None for r in data],.5),
                                   gated=metrics(data,probabilities(data,chosen["head"]),chosen["threshold"]))
    require(source_snapshot()==snapshot and sha(base)==FROZEN and sha(probe)==previous["probe_sha256"]
            and sha(ROOT/BUNDLE)==previous["bundle_sha256"] and sha(policy)==policy_sha
            and sha(work/"selection-lock.json")==locked,"experiment drift")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot_sha256=snapshot,base_sha256=FROZEN,probe_sha256=sha(probe),
                original_report_sha256=sha(a.report),selector_sha256=policy_sha,
                script_sha256=sha(Path(__file__)),bundle_sha256=previous["bundle_sha256"],
                rubric_groups=groups,overlap_removed=shared,train_episodes=len(records["train"]),
                calibration_episodes=len(records["calibration"]),calibration=lock,evaluation=evaluation,
                files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
                limitations=["Synthetic matched-cardinality replacement controls, not independent OOD or formal FAR.",
                    "C103 holdout already exposed; if screened in, evaluation is a retrospective diagnostic only.",
                    "No production admission or probability rewriting. Gate can only suppress resolved outcomes.",
                    "Rubric-text split does not prove independent semantic-family or backbone separation.",
                    "No heldout run when strict calibration fails."])
    write(a.out,report)
    print("C104 complete",selected["selected"] is not None,flush=True)


if __name__=="__main__":
    main()
