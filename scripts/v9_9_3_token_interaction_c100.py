#!/usr/bin/env python3
"""C100 token interaction retrieval screening on class-disjoint development."""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.preprocessing import StandardScaler

from v9_9_3_build_evidence import ROOT, source_snapshot, sha
from v9_9_3_lexical_anchor_c97 import partition, check_partition
from v9_9_3_pair_specialist_c99 import groups, read, write, require, FROZEN, DOMAINS

DIM=12
MIXES=(.25,.5,.75,1.)
REGULARIZATION=(.1,1.,10.)


def standardize(x):
    x=np.asarray(x,dtype=np.float64)
    return (x-x.mean())/max(float(x.std()),1e-8)


def rank(row, policy):
    x=np.asarray(row["features"],dtype=np.float64)
    require(x.shape==(len(row["runtime_scores"]),DIM) and np.isfinite(x).all(),"invalid feature array")
    if policy is None:
        return row["runtime_rank"][0]
    scores=(1-policy["mix"])*standardize(row["runtime_scores"])+policy["mix"]*standardize(
        x@np.asarray(policy["weights"])+policy["bias"])
    require(np.isfinite(scores).all(),"invalid rank scores")
    return int(np.argmax(scores))


def fit(rows, observed, regularization):
    diffs=[]
    for r,o in zip(rows,observed):
        if r["gold"]<0: continue
        x=np.asarray(o["features"],dtype=np.float64)
        gold=r["gold"]
        hard=[j for j in o["runtime_rank"] if j!=gold][:5]
        require(len(hard)>0,"no negative")
        for j in hard:
            diffs.append(x[gold]-x[j])
    x=np.asarray(diffs)
    require(x.ndim==2 and x.shape[1]==DIM and np.isfinite(x).all(),"invalid differences")
    x=np.concatenate((x,-x),axis=0)
    y=np.concatenate((np.ones(len(diffs)),np.zeros(len(diffs))))
    scaler=StandardScaler(with_mean=False).fit(x)
    model=LogisticRegression(C=regularization,fit_intercept=False,max_iter=1000).fit(scaler.transform(x),y)
    require(model.n_iter_[0]<1000,"nonconvergent fit")
    return dict(weights=(model.coef_[0]/scaler.scale_).tolist(),bias=0.,mix=1.),len(diffs)


def summarize(rows, observed, policy=None):
    counts={}
    for r,o in zip(rows,observed):
        if r["gold"]<0: continue
        k=r["domain"]+":"+r["surface"]
        v=counts.setdefault(k,{"total":0,"correct":0,"rescued":0,"regressed":0})
        before=o["runtime_rank"][0]==r["gold"]
        after=rank(o,policy)==r["gold"]
        v["total"]+=1;v["correct"]+=after;v["rescued"]+=after and not before;v["regressed"]+=before and not after
    return {k:{**v,"top1":v["correct"]/v["total"]} for k,v in counts.items()}


def choose(train, tr, cal, ca):
    base=summarize(cal,ca)
    screened=[]
    for c in REGULARIZATION:
        head,n=fit(train,tr,c)
        for mix in MIXES:
            p={**head,"mix":mix}
            metrics=summarize(cal,ca,p)
            deltas=[metrics[k]["top1"]-base[k]["top1"] for k in base]
            macro=sum(deltas)/len(deltas)
            screened.append(dict(regularization=c,policy=p,training_differences=n,metrics=metrics,
                                 worst_delta=min(deltas),macro_delta=macro,
                                 passed=min(deltas)>=-1e-12 and macro>=.01))
    best=max(screened,key=lambda x:(x["passed"],x["worst_delta"],x["macro_delta"],-x["policy"]["mix"],-x["regularization"]))
    return dict(baseline=base,best=best,screened=screened,passed=best["passed"])


def run(probe,base,work,name,documents,rows,snapshot,policy=None):
    inventory=work/(name+"-inventory.json")
    if not inventory.exists():
        write(inventory,dict(train_documents=documents,groups=[{k:r[k] for k in ("id","query","candidates")} for r in rows]))
    args=[str(probe),str(base),str(inventory)]
    if policy is not None:args.append(str(policy))
    binary_sha=sha(probe);base_sha=sha(base);inv_sha=sha(inventory)
    p=subprocess.run(args,cwd=ROOT,capture_output=True,encoding="utf8",errors="strict",timeout=900)
    with (work/(name+".log")).open("x",encoding="utf8") as log:
        log.write(json.dumps(dict(argv=args,exit_code=p.returncode,source_snapshot=snapshot))+"\n"+p.stderr)
    require(p.returncode==0,"Rust capture failed")
    data=json.loads(p.stdout)
    require(data["source_snapshot"]==snapshot==source_snapshot() and data["artifact_sha256"]==base_sha==sha(base)
            and data["inventory_sha256"]==inv_sha==sha(inventory) and sha(probe)==binary_sha
            and data["policy_sha256"]==(sha(policy) if policy else None),"capture identity mismatch")
    require(data["idf_documents"]==len(documents) and data["idf_vocabulary"]>0,"IDF inventory mismatch")
    require([o["id"] for o in data["rows"]]==[r["id"] for r in rows],"case inventory mismatch")
    for r,o in zip(rows,data["rows"]):
        n=len(r["candidates"])
        require(sorted(o["runtime_rank"])==list(range(n)) and len(o["features"])==n and len(o["runtime_scores"])==n
                and np.isfinite(np.asarray(o["features"])).all() and np.isfinite(o["runtime_scores"]).all()
                and type(o["runtime_accepted"]) is bool,"invalid captured features")
    write(work/(name+"-capture.json"),data)
    return data


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("base","probe","work","out"):p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args();base=a.base.resolve();probe=a.probe.resolve();work=a.work.resolve()
    require(not work.exists() and not a.out.exists() and sha(base)==FROZEN,"invalid output or model")
    snapshot=source_snapshot();binary_sha=sha(probe)
    paths=[Path("data/eval/v9/natural_splits.json")]+[Path(f"data/eval/v9/{d}_descriptions.json") for d in DOMAINS]+[
        Path(f"data/datasets/dev_export/{d}/{s}.jsonl") for d in DOMAINS for s in ("train","calibration","validation")]
    pins={f.as_posix():sha(ROOT/f) for f in paths}
    registry=read(ROOT/paths[0]);desc={d:read(ROOT/f"data/eval/v9/{d}_descriptions.json") for d in DOMAINS}
    train,cal,val=[{d:partition(ROOT,d,s,registry[d]) for d in DOMAINS} for s in ("train","calibration","validation")]
    removed=check_partition(train,cal,val)
    documents=[r["text"] for _,rows in train.values() for r in rows]
    tr=[r for r in groups(train,desc,"train") if r["gold"]>=0]
    ca=[r for r in groups(cal,desc,"cal") if r["gold"]>=0]
    work.mkdir(parents=True)
    print("training",len(tr),"calibration",len(ca),"idf documents",len(documents),flush=True)
    train_cap=run(probe,base,work,"train",documents,tr,snapshot)
    cal_cap=run(probe,base,work,"cal",documents,ca,snapshot)
    selection=choose(tr,train_cap["rows"],ca,cal_cap["rows"])
    policy=work/"policy.json";write(policy,selection["best"]["policy"])
    lock=work/"selection-lock.json";write(lock,selection)
    locked=sha(lock);policy_sha=sha(policy)
    print("calibration selected",json.dumps(selection["best"]),flush=True)
    rust=run(probe,base,work,"cal-replay",documents,ca,snapshot,policy)
    for before,after in zip(cal_cap["rows"],rust["rows"]):
        require({k:v for k,v in before.items() if k!="research_winner"}=={k:v for k,v in after.items() if k!="research_winner"},
                "frozen runtime changed")
        require(rank(before,selection["best"]["policy"])==after["research_winner"],"Python/Rust rank mismatch")
    evaluated=None
    if selection["passed"]:
        ev=[r for r in groups(val,desc,"eval") if r["gold"]>=0]
        cap=run(probe,base,work,"eval",documents,ev,snapshot,policy)
        require(all(rank(o,selection["best"]["policy"])==o["research_winner"] for o in cap["rows"]),"eval Rust replay mismatch")
        evaluated=dict(baseline=summarize(ev,cap["rows"]),research=summarize(ev,cap["rows"],selection["best"]["policy"]))
    require(sha(lock)==locked and sha(policy)==policy_sha and sha(base)==FROZEN and sha(probe)==binary_sha
            and source_snapshot()==snapshot and all(sha(ROOT/f)==h for f,h in pins.items()),"input drift")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                base_sha256=FROZEN,source_snapshot_sha256=snapshot,probe_sha256=binary_sha,
                script_sha256=sha(Path(__file__)),inputs=pins,train_overlap_removed=removed,
                training_queries=len(tr),calibration_queries=len(ca),idf_documents=len(documents),
                idf_vocabulary=train_cap["idf_vocabulary"],selection=selection,policy_sha256=policy_sha,
                selection_lock_sha256=locked,rust_rank_parity=len(ca),evaluation=evaluated,
                files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
                limitations=["Research-only ranker, not ALRSR1 or serving integration. No acceptance or authorization changed.",
                             "Train-only IDF and pair differences against five hardest runtime-ranked alternatives.",
                             "Single seed, class-disjoint calibration; exposed validation only if strict screen passes.",
                             "No FAR measurement or gate credit; present pools only."])
    write(a.out,report)
    print("C100 completed",selection["passed"],flush=True)


if __name__=="__main__":
    main()
