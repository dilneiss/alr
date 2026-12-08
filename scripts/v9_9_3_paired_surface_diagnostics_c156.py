"""C156: paired-surface retrieval diagnostics, no fit or production admission.

Measure candidate description geometry and whether supplying both existing
descriptions changes retrieval. Both development pools are already exposed.
"""
from __future__ import annotations

import argparse
from pathlib import Path
from collections import Counter
import numpy as np

from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, unit, VIEWS
from v9_9_3_contextual_translation_replication_c154 import partition, MANIFEST_SHA
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_translation_c150 import best
from v9_9_3_build_evidence import source_snapshot

C155_SHA = "e102a2596a3a93e49ac218f2c3fe6c1e84ae57dd980479db3ff729ddd7f6b843"


def rank(scores, gold):
    scores=np.asarray(scores,dtype=np.float64)
    require(scores.ndim==1 and len(scores)>1 and np.isfinite(scores).all() and 0<=gold<len(scores),"invalid ranking")
    # Conservative tied rank: all tied candidates count ahead of the gold.
    return int(np.count_nonzero(scores>=scores[gold]-1e-12))


def geometry(primary, paraphrase):
    a,b=unit(primary),unit(paraphrase)
    require(a.shape==b.shape and len(a)>1,"invalid paired descriptions")
    cross=a@b.T
    result=[]
    for i in range(len(a)):
        others=cross[i].copy();others[i]=-np.inf
        neighbor=int(np.argmax(others))
        result.append(dict(index=i,own_similarity=float(cross[i,i]),nearest_other=neighbor,
                           nearest_other_similarity=float(others[neighbor]),
                           margin=float(cross[i,i]-others[neighbor])))
    return result


def paired_row(primary, paraphrase, gold):
    a,b=np.asarray(primary,dtype=np.float64),np.asarray(paraphrase,dtype=np.float64)
    require(a.shape==b.shape and a.ndim==1 and len(a)>1 and np.isfinite(a).all() and np.isfinite(b).all(),"invalid paired scores")
    variants={"primary":a,"paraphrase":b,"mean":(a+b)/2,"max":np.maximum(a,b)}
    return dict(gold=int(gold),predictions={k:best(v) for k,v in variants.items()},
                ranks={k:rank(v,gold) for k,v in variants.items()})


def summarize(rows):
    require(bool(rows),"empty observations")
    correct=lambda r,k:r["predictions"][k]==r["gold"]
    counts={k:sum(correct(r,k) for r in rows) for k in ("primary","paraphrase","mean","max")}
    return dict(total=len(rows),correct=counts,
                both_correct=sum(correct(r,"primary") and correct(r,"paraphrase") for r in rows),
                primary_only=sum(correct(r,"primary") and not correct(r,"paraphrase") for r in rows),
                paraphrase_only=sum(correct(r,"paraphrase") and not correct(r,"primary") for r in rows),
                neither_correct=sum(not correct(r,"primary") and not correct(r,"paraphrase") for r in rows),
                either_top3=sum(min(r["ranks"]["primary"],r["ranks"]["paraphrase"])<=3 for r in rows),
                neither_top3=sum(min(r["ranks"]["primary"],r["ranks"]["paraphrase"])>3 for r in rows),
                primary_top3=sum(r["ranks"]["primary"]<=3 for r in rows),
                paraphrase_top3=sum(r["ranks"]["paraphrase"]<=3 for r in rows))


def main():
    from v9_9_3_contextual_screen_c132 import MODEL, Teacher, verify_manifest
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    prior=ROOT/"data/audit/v9/v9.9.3/candidate-interaction-c155.json"
    require(sha(mp)==MANIFEST_SHA and sha(prior)==C155_SHA,"historical drift")
    manifest=read(mp)
    pins={mp:MANIFEST_SHA,prior:C155_SHA,**{split/n:h for n,h in manifest["files"].items()},
          **{ROOT/r:h for r,h in PINS.items()},**verify_manifest(MODEL)}
    for name in ("v9_9_3_paired_surface_diagnostics_c156.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_contextual_screen_c132.py","v9_9_3_inner_split_c133.py","v9_9_3_contrastive_surfaces_c131.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous)
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,fit=False,exposed_development_only=True,
                  variants=["primary","paraphrase","mean","max"],tie_policy="unresolved top1; conservative rank",
                  limitations="Mean and max consume two descriptions per candidate, unlike the single-view benchmark. Not comparable gate results.",
                  inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    teacher=Teacher(MODEL);history=read(prior)["observations"]
    metrics={};observations={};geometries={}
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for domain in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==domain),key=lambda g:g["label"])
            rows=[r for g in classes for r in g["queries"]]
            gold=np.repeat(np.arange(len(classes)),PER_CLASS)
            q=unit(teacher.embed([r["text"] for r in rows],"query: ").numpy())
            c=[unit(teacher.embed([g["descriptions"][v] for g in classes],"passage: ").numpy()) for v in VIEWS]
            scores=[q@x.T for x in c]
            name=pool+":"+domain
            result=[dict(id=r["id"],**paired_row(x,y,int(g))) for r,x,y,g in zip(rows,*scores,gold)]
            for v in VIEWS:
                expected=[dict(id=r["id"],gold=r["gold"],direct=r["direct"]) for r in history[name+":"+v]]
                actual=[dict(id=r["id"],gold=r["gold"],direct=r["predictions"][v]) for r in result]
                require(actual==expected,"historical ranking drift")
            m=summarize(result)
            geo=geometry(*c)
            counts=Counter()
            for r in result:
                if r["predictions"]["primary"]!=r["gold"] and r["predictions"]["paraphrase"]!=r["gold"]:
                    counts[r["gold"]]+=1
            for row,g in zip(geo,classes):
                row.update(label=g["label"],both_wrong_queries=counts[row["index"]])
            m["description_pairs_cross_confused"]=sum(g["margin"]<=0 for g in geo)
            m["description_pairs"]=len(geo)
            metrics[name]=m;observations[name]=result;geometries[name]=geo
            print(name,m,flush=True)
    require(set(metrics)=={p+":"+d for p in ("c133","c154") for d in DOMAINS} and source_snapshot()==SNAPSHOT,"inventory/source drift")
    verify_pins(pins)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,protocol=protocol,protocol_sha256=pins[pp],metrics=metrics,
                observations=observations,geometry=geometries,
                limitations=["Previously exposed development pools, no independent or protected evaluation.",
                             "Either-view top-k uses gold retrospectively, not a deployable ranking policy.",
                             "Embedding-neighbor geometry is not proof of natural-language ambiguity.",
                             "Two-description variants change the supplied information; no frozen ALR gain or gate credit."])
    write(a.out,report)


if __name__=="__main__":
    main()
