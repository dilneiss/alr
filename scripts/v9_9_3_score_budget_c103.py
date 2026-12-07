#!/usr/bin/env python3
"""C103: rubric-disjoint synthetic evidence-selection experiment (CPU only)."""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.preprocessing import StandardScaler

from v9_9_3_build_evidence import ROOT, sha, source_snapshot
from v9_9_3_score_training_data import clean_score_rows

BUNDLE = Path("data/cache/v9_6_train_bundle_v2.json")
FROZEN = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def stable(value):
    return hashlib.sha256(json.dumps(value,ensure_ascii=False,sort_keys=True).encode()).hexdigest()


def write(path, value):
    with path.open("x",encoding="utf8") as f:
        json.dump(value,f,ensure_ascii=False,allow_nan=False,indent=1);f.write("\n")


def key(text):
    return " ".join(text.casefold().split())


def split_rows(rows):
    rubric_keys = sorted({stable(r["levels"]) for r in rows})
    require(len(rubric_keys)>=12,"insufficient rubric groups")
    n=len(rubric_keys)//4
    groups=[set(rubric_keys[2*n:]),set(rubric_keys[:n]),set(rubric_keys[n:2*n])]
    # Remove shared normalized texts from every partition, rather than
    # allowing a translated rubric alias with the identical query to leak.
    partitions=[[r for r in rows if stable(r["levels"]) in g] for g in groups]
    keys=[{key(r["text"]) for r in p} for p in partitions]
    shared=(keys[0]&keys[1])|(keys[0]&keys[2])|(keys[1]&keys[2])
    partitions=[[r for r in p if key(r["text"]) not in shared] for p in partitions]
    require(all(len(p)>=5 for p in partitions),"insufficient independent rows")
    return partitions,[len(g) for g in groups],len(shared)


def episodes(rows):
    out=[]
    for row in rows:
        # No target text/level or labels appear in the Rust inventory.
        others=[r for r in rows if r["levels"]!=row["levels"] and key(r["text"])!=key(row["text"])]
        others=sorted(others,key=lambda r:(r.get("language")!=row.get("language"),stable([row["text"],r["text"]])))
        unique={}
        for r in others:
            unique.setdefault(key(r["text"]),r)
        pool=list(unique.values())
        require(len(pool)>=4,"insufficient distractors")
        # Two deterministic variants, sampling only inside the partition.
        for rep in range(2):
            docs=[r["text"] for r in pool[rep:rep+4]]+[row["text"]]
            require(len(docs)==5,"invalid distractor inventory")
            rng=np.random.default_rng(int(stable([row["text"],row["levels"],rep])[:8],16))
            order=rng.permutation(len(docs)).tolist()
            out.append(dict(id=stable([row["text"],row["levels"],rep]),levels=row["levels"],
                documents=[docs[i] for i in order],target=order.index(4),gold=row["gold_level"]))
    require(len({r["id"] for r in out})==len(out),"duplicate episodes")
    return out


def capture(probe,base,work,name,rows,snapshot,policy=None):
    manifest=work/(name+"-inventory.json")
    write(manifest,[{k:r[k] for k in ("id","levels","documents")} for r in rows])
    args=[str(probe),str(base),str(manifest)]
    if policy:args.append(str(policy))
    bp,mp,ip=sha(probe),sha(base),sha(manifest)
    proc=subprocess.run(args,cwd=ROOT,capture_output=True,encoding="utf8",errors="strict",timeout=900)
    with (work/(name+".log")).open("x",encoding="utf8") as f:
        f.write(json.dumps(dict(argv=args,exit_code=proc.returncode))+"\n"+proc.stderr)
    require(proc.returncode==0,"probe failed: "+proc.stderr[-1000:])
    data=json.loads(proc.stdout)
    require(data["source_snapshot"]==snapshot==source_snapshot() and data["artifact_sha256"]==mp==sha(base)
        and data["inventory_sha256"]==ip==sha(manifest) and sha(probe)==bp
        and data["policy_sha256"]==(sha(policy) if policy else None)
        and data["research_only"] is True and data["action_authorized"] is False,"capture identity mismatch")
    require([r["id"] for r in data["rows"]]==[r["id"] for r in rows],"capture inventory mismatch")
    for row,obs in zip(rows,data["rows"]):
        n=len(row["documents"])
        x=np.asarray(obs["features"])
        require(x.shape==(n,6) and np.isfinite(x).all() and len(obs["document_tokens"])==n,"invalid features")
        for o in [obs["baseline"],*obs["documents"]]:
            require(o["action_authorized"] is False and type(o["abstained"]) is bool,"invalid result")
        if policy:
            research=obs["research"]
            selected=research["selected"]
            require(sorted(research["order"])==list(range(n)) and len(selected)==len(set(selected))
                and set(selected)<=set(range(n)) and research["tokens"]<=data["budget"],"invalid budget result")
            require((research["outcome"] is not None)==bool(selected),"empty packed input")
            if selected:require(research["outcome"]["action_authorized"] is False,"unexpected authorization")
    write(work/(name+"-capture.json"),data)
    return data


def train(rows,capture):
    X=[];Y=[]
    for r,o in zip(rows,capture["rows"]):
        X.extend(o["features"]);Y.extend(int(i==r["target"]) for i in range(len(r["documents"])))
    X=np.asarray(X);Y=np.asarray(Y)
    scaler=StandardScaler().fit(X)
    model=LogisticRegression(C=1.,class_weight="balanced",max_iter=1000).fit(scaler.transform(X),Y)
    require(model.n_iter_[0]<1000,"fit did not converge")
    weights=model.coef_[0]/scaler.scale_
    return dict(weights=weights.tolist(),bias=float(model.intercept_[0]-weights@scaler.mean_))


def summarize(rows,capture,research=False):
    n=len(rows);accepted=modal=exact=target=overflow=0;errors=[]
    for r,o in zip(rows,capture["rows"]):
        if research:
            w=o["research"];out=w["outcome"];target+=r["target"] in w["selected"];overflow+=w["tokens"]>capture["budget"]
        else:
            out=o["baseline"];overflow+=o["joined_tokens"]>capture["budget"]
        if out is not None and not out["abstained"]:
            accepted+=1;modal+=out["level"]==r["gold"];exact+=round(out["score"],3)==r["gold"]
            errors.append(abs(out["score"]-r["gold"]))
    return dict(episodes=n,accepted=accepted,modal_correct=modal,exact_correct=exact,
        accepted_mae=float(np.mean(errors)) if errors else None,overflow=overflow,
        target_retained=target if research else None)


def qualifies(base,new):
    return (new["accepted"]>=base["accepted"] and new["modal_correct"]>=base["modal_correct"]+1
        and new["exact_correct"]>=base["exact_correct"] and new["accepted_mae"] is not None
        and base["accepted_mae"] is not None and new["accepted_mae"]<=base["accepted_mae"]
        and new["overflow"]==0 and new["target_retained"]>=.9*new["episodes"])


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("base","probe","work","out"):p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args();base=a.base.resolve();probe=a.probe.resolve();work=a.work.resolve()
    require(not work.exists() and not a.out.exists() and sha(base)==FROZEN,"invalid output or model")
    snapshot=source_snapshot();binary_sha=sha(probe);bundle_sha=sha(ROOT/BUNDLE)
    raw=json.loads((ROOT/BUNDLE).read_bytes())["score_train"]
    rows,conflicts,redundant=clean_score_rows(raw)
    parts,groups,shared=split_rows(rows)
    tr,ca=map(episodes,parts[:2])
    work.mkdir(parents=True)
    print("rubric groups",groups,"rows",[len(p) for p in parts],"train/cal",len(tr),len(ca),flush=True)
    tc=capture(probe,base,work,"train",tr,snapshot)
    cc=capture(probe,base,work,"cal",ca,snapshot)
    head=train(tr,tc)
    before=summarize(ca,cc);choices=[]
    for top_one in (False,True):
        policy={**head,"top_one":top_one}
        path=work/("top-one.json" if top_one else "packed.json")
        write(path,policy)
        cp=capture(probe,base,work,"cal-"+path.stem,ca,snapshot,path)
        for l,r in zip(cc["rows"],cp["rows"]):
            require({k:v for k,v in l.items() if k!="research"}=={k:v for k,v in r.items() if k!="research"},"baseline drift")
            scores=np.asarray(r["features"])@np.asarray(head["weights"])+head["bias"]
            require(sorted(range(len(scores)),key=lambda i:(-scores[i],i))==r["research"]["order"],"Rust ranking mismatch")
        m=summarize(ca,cp,True)
        choices.append(dict(policy=path.name,metrics=m,passed=qualifies(before,m)))
    best=max(choices,key=lambda c:(c["passed"],c["metrics"]["modal_correct"],c["metrics"]["exact_correct"],-float(c["metrics"]["accepted_mae"] or 999)))
    lock=dict(baseline=before,choices=choices,selected=best)
    write(work/"selection-lock.json",lock);lock_sha=sha(work/"selection-lock.json")
    print("calibration",json.dumps(lock),flush=True)
    evaluation=None
    if best["passed"]:
        ev=episodes(parts[2]);ep=capture(probe,base,work,"heldout",ev,snapshot,work/best["policy"])
        evaluation=dict(baseline=summarize(ev,ep),research=summarize(ev,ep,True))
        print("heldout",json.dumps(evaluation),flush=True)
    require(source_snapshot()==snapshot and sha(base)==FROZEN and sha(probe)==binary_sha
            and sha(ROOT/BUNDLE)==bundle_sha and sha(work/"selection-lock.json")==lock_sha,"input drift")
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=FROZEN,
                source_snapshot_sha256=snapshot,probe_sha256=binary_sha,bundle_sha256=bundle_sha,
                script_sha256=sha(Path(__file__)),rubric_groups=groups,partition_rows=[len(p) for p in parts],
                overlap_keys_removed=shared,quarantined_conflict_groups=len(conflicts),redundant_rows=redundant,
                training_episodes=len(tr),calibration_episodes=len(ca),token_budget=tc["budget"],
                calibration=lock,evaluation=evaluation,files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
                limitations=["Synthetic single-target records with unrelated distractors from the same partition; not real multi-document entailment.",
                    "Exact rubric-text groups and normalized query disjointness, not independent semantic families or pretrained-backbone holdout.",
                    "Existing training-derived data only. No Decisions regression or protected evaluation used for policy selection.",
                    "No acceptance calibration for packed evidence; no serving integration or gate credit."])
    write(a.out,report)
    print("C103 complete",best["passed"],flush=True)


if __name__=="__main__":
    main()
