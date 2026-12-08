"""C155: candidate-conditioned diagonal interaction ranker.

Fit on the 83 C154 fit classes only. Evaluate on the two previously exposed
27-class development pools; neither pool is independent qualification.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import numpy as np
from sklearn.linear_model import LogisticRegression
from threadpoolctl import threadpool_limits

from v9_9_3_contextual_translation_replication_c154 import partition, MANIFEST_SHA
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, unit, VIEWS
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_translation_c150 import best
from v9_9_3_build_evidence import source_snapshot

NEGATIVES=5
REGULARIZATION=.01
C154_SHA="ee5847a2ac070e9f59d309fcdcbb26cc12b2066bbd404883a11ee87d244586bf"
EXPOSURE_SHA="7b02586e3f70b965447481ec0c3c064bc38f53039d7b9b56f41a104c06b94d45"


def features(q,c):
    q,c=np.asarray(q,dtype=np.float64),np.asarray(c,dtype=np.float64)
    require(q.ndim==1 and c.ndim==2 and c.shape[1]==len(q) and np.isfinite(q).all() and np.isfinite(c).all(),"invalid embeddings")
    # Diagonal bilinear terms plus coordinate-wise mismatch; no label IDs.
    return np.column_stack((c@q,c*q,np.abs(c-q)))


def contrasts(q,c,gold):
    require(len(q)==len(gold) and len(c)>NEGATIVES,"invalid fit inventory")
    out=[]
    for x,g in zip(q,gold):
        require(0<=g<len(c),"invalid gold")
        f=features(x,c)
        negatives=[int(i) for i in np.argsort(-f[:,0],kind="stable") if i!=g][:NEGATIVES]
        out.extend(f[g]-f[negatives])
    return np.asarray(out)


def score(q,c,weights,scale):
    f=features(q,c)
    require(weights.shape==scale.shape==(f.shape[1],) and np.isfinite(weights).all() and np.isfinite(scale).all() and (scale>0).all(),"invalid ranker")
    return f[:,0],(f/scale)@weights


def encoded_views(teacher,groups):
    for d in DOMAINS:
        classes=sorted((g for g in groups if g["domain"]==d),key=lambda g:g["label"])
        rows=[r for g in classes for r in g["queries"]]
        q=unit(teacher.embed([r["text"] for r in rows],"query: ").numpy())
        gold=np.repeat(np.arange(len(classes)),PER_CLASS)
        for v in VIEWS:
            c=unit(teacher.embed([g["descriptions"][v] for g in classes],"passage: ").numpy())
            yield d+":"+v,rows,q,c,gold


def summarize(rows):
    require(bool(rows),"empty view")
    return dict(total=len(rows),direct=sum(r["direct"]==r["gold"] for r in rows),
                candidate=sum(r["candidate"]==r["gold"] for r in rows),
                rescued=sum(r["direct"]!=r["gold"] and r["candidate"]==r["gold"] for r in rows),
                regressed=sum(r["direct"]==r["gold"] and r["candidate"]!=r["gold"] for r in rows))


def verdict(metrics):
    require(len(metrics)==8,"incomplete diagnostic views")
    delta=[(m["candidate"]-m["direct"])/m["total"] for m in metrics.values()]
    return dict(macro_delta=sum(delta)/8,worst_delta=min(delta),diagnostic_pass=min(delta)>=0 and sum(delta)/8>=.01,
                teacher_eligible=False,promotion_eligible=False)


def main():
    from v9_9_3_contextual_screen_c132 import MODEL, Teacher, verify_manifest
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    prev=ROOT/"data/audit/v9/v9.9.3/contextual-translation-replication-c154.json"
    ep=ROOT/"target/c154-contextual-translation-replication/exposure.json"
    require(sha(mp)==MANIFEST_SHA and sha(prev)==C154_SHA and sha(ep)==EXPOSURE_SHA,"historical drift")
    manifest=read(mp);exposure=read(ep)
    pins={mp:MANIFEST_SHA,prev:C154_SHA,ep:EXPOSURE_SHA,**{split/n:h for n,h in manifest["files"].items()},**{ROOT/r:h for r,h in PINS.items()},**verify_manifest(MODEL)}
    for name in ("v9_9_3_candidate_interaction_c155.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_contextual_screen_c132.py","v9_9_3_inner_split_c133.py","v9_9_3_contrastive_surfaces_c131.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    verify_pins(pins)
    canonical_data,_=canonical_inventory();canonical=canonical_role_digests(canonical_data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous)
    for role,groups in roles.items():
        require(exposure["classes"][role]==[dict(domain=g["domain"],label=g["label"],query_ids=[r["id"] for r in g["queries"]]) for g in groups],"exposure drift")
    require(len(roles["inner-fit"])==83 and len(roles["inner-selection"])==len(previous["inner-selection"])==27,"unexpected inventory")
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,features=["cosine","elementwise_product","absolute_difference"],negatives=NEGATIVES,
                  regularization=REGULARIZATION,scale="train contrast RMS with floor 1e-6",
                  criterion="all eight views nonregressing and macro gain >=1pp",exposed_development_only=True,
                  inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    teacher=Teacher(MODEL)
    with threadpool_limits(limits=4):
        x=np.concatenate([contrasts(q,c,gold) for _,_,q,c,gold in encoded_views(teacher,roles["inner-fit"])])
        scale=np.maximum(np.sqrt((x*x).mean(axis=0)),1e-6)
        z=x/scale
        lr=LogisticRegression(C=REGULARIZATION,fit_intercept=False,solver="lbfgs",max_iter=1000,tol=1e-7)
        lr.fit(np.concatenate((z,-z)),np.concatenate((np.ones(len(z)),np.zeros(len(z)))))
        require(int(lr.n_iter_[0])<1000,"fit did not converge")
        weights=lr.coef_[0]
        wp=a.work/"weights.json";write(wp,dict(weights=weights.tolist(),scale=scale.tolist(),contrasts=len(x)));pins[wp]=sha(wp)
        verify_pins(pins)
        lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],weights_sha256=pins[wp]));pins[lock]=sha(lock)
        print("Fit contrasts:",len(x),"features:",len(weights),flush=True)
        metrics={};observations={}
        for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
            for view,rows,q,c,gold in encoded_views(teacher,groups):
                result=[]
                for r,v,g in zip(rows,q,gold):
                    direct,candidate=score(v,c,weights,scale)
                    result.append(dict(id=r["id"],gold=int(g),direct=best(direct),candidate=best(candidate)))
                name=pool+":"+view;metrics[name]=summarize(result);observations[name]=result
                print(name,metrics[name],flush=True)
    require(source_snapshot()==SNAPSHOT,"source drift");verify_pins(pins)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=SNAPSHOT,
                protocol=protocol,selection_lock_sha256=pins[lock],fit_contrasts=len(x),features=len(weights),
                metrics=metrics,observations=observations,decision=verdict(metrics),
                limitations=["Both selection pools previously exposed; no independent or protected evaluation.",
                             "E5 offline comparator only; no native student, OOS, acceptance or gate credit."])
    write(a.out,report);print(report["decision"],flush=True)


if __name__=="__main__":
    main()
