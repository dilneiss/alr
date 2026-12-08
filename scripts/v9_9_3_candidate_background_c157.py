"""C157: candidate-specific background verification within a fixed top-three shortlist.

Estimate score location and scale using only disjoint fit queries. No learned
threshold, protected partition, production change, or independent gate credit.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import numpy as np

from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, unit, VIEWS
from v9_9_3_contextual_translation_replication_c154 import partition, MANIFEST_SHA
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_translation_c150 import best
from v9_9_3_build_evidence import source_snapshot

C156_SHA="714d78dd2f1954d5be73759f7ff269a2ee3515cda37bf1a7466a7f135f9f7db9"
K=3
FLOOR=1e-6


def background(reference,candidates):
    r,c=unit(reference),unit(candidates)
    require(r.shape[1]==c.shape[1] and len(r)>=2,"invalid background inventory")
    scores=r@c.T
    return scores.mean(axis=0),np.maximum(scores.std(axis=0),FLOOR)


def verify(scores,mean,scale):
    s,m,d=map(lambda a:np.asarray(a,dtype=np.float64),(scores,mean,scale))
    require(s.ndim==1 and s.shape==m.shape==d.shape and len(s)>K and all(np.isfinite(x).all() for x in (s,m,d)) and (d>=FLOOR).all(),"invalid score inventory")
    order=np.argsort(-s,kind="stable")
    # Do not choose arbitrary IDs at a tied shortlist boundary.
    if s[order[K-1]]-s[order[K]]<=1e-12:
        return best(s),None,"boundary_tie"
    shortlist=order[:K]
    z=(s[shortlist]-m[shortlist])/d[shortlist]
    winner=best(z)
    return (int(shortlist[winner]) if winner is not None else None),shortlist.tolist(),"verified"


def summarize(rows):
    require(bool(rows),"empty rows")
    return dict(total=len(rows),direct=sum(r["direct"]==r["gold"] for r in rows),
                candidate=sum(r["candidate"]==r["gold"] for r in rows),
                rescued=sum(r["direct"]!=r["gold"] and r["candidate"]==r["gold"] for r in rows),
                regressed=sum(r["direct"]==r["gold"] and r["candidate"]!=r["gold"] for r in rows),
                shortlist_contains_gold=sum(r["shortlist"] is not None and r["gold"] in r["shortlist"] for r in rows),
                boundary_ties=sum(r["shortlist"] is None for r in rows))


def main():
    from v9_9_3_contextual_screen_c132 import MODEL,Teacher,verify_manifest
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    prior=ROOT/"data/audit/v9/v9.9.3/paired-surface-diagnostics-c156.json"
    require(sha(mp)==MANIFEST_SHA and sha(prior)==C156_SHA,"historical drift")
    manifest=read(mp)
    pins={mp:MANIFEST_SHA,prior:C156_SHA,**{split/n:h for n,h in manifest["files"].items()},
          **{ROOT/r:h for r,h in PINS.items()},**verify_manifest(MODEL)}
    for name in ("v9_9_3_candidate_background_c157.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_contextual_screen_c132.py","v9_9_3_inner_split_c133.py","v9_9_3_contrastive_surfaces_c131.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous)
    fit=roles["inner-fit"]
    require(len(fit)==83 and len(roles["inner-selection"])==len(previous["inner-selection"])==27,"unexpected class inventory")
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,k=K,scale_floor=FLOOR,
                  rule="rank top3 by candidate-specific z score relative to unrelated fit queries; boundary ties retain direct prediction",
                  criterion="all eight views nonregressing and macro gain >=1pp",
                  exposed_development_only=True,inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    teacher=Teacher(MODEL)
    refs={}
    for domain in DOMAINS:
        rows=[r for g in fit if g["domain"]==domain for r in g["queries"]]
        refs[domain]=unit(teacher.embed([r["text"] for r in rows],"query: ").numpy())
    # Candidate descriptions are available inputs. No selection query enters
    # the background estimate or the locked verifier statistics.
    stats={};candidate_vectors={}
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for domain in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==domain),key=lambda g:g["label"])
            for v in VIEWS:
                name=pool+":"+domain+":"+v
                c=unit(teacher.embed([g["descriptions"][v] for g in classes],"passage: ").numpy())
                m,d=background(refs[domain],c)
                candidate_vectors[name]=c
                stats[name]=dict(labels=[g["label"] for g in classes],mean=m.tolist(),scale=d.tolist(),reference_queries=len(refs[domain]))
    wp=a.work/"background.json";write(wp,stats);pins[wp]=sha(wp)
    verify_pins(pins)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],background_sha256=pins[wp]));pins[lock]=sha(lock)
    print("Background reference counts:",{d:len(r) for d,r in refs.items()},flush=True)
    history=read(prior)["observations"]
    metrics={};observations={}
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for domain in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==domain),key=lambda g:g["label"])
            rows=[r for g in classes for r in g["queries"]]
            gold=np.repeat(np.arange(len(classes)),PER_CLASS)
            q=unit(teacher.embed([r["text"] for r in rows],"query: ").numpy())
            for v in VIEWS:
                name=pool+":"+domain+":"+v
                s=q@candidate_vectors[name].T
                m,d=stats[name]["mean"],stats[name]["scale"]
                result=[]
                for r,g,scores in zip(rows,gold,s):
                    candidate,shortlist,status=verify(scores,m,d)
                    result.append(dict(id=r["id"],gold=int(g),direct=best(scores),candidate=candidate,shortlist=shortlist,status=status))
                expected=[dict(id=r["id"],gold=r["gold"],direct=r["predictions"][v]) for r in history[pool+":"+domain]]
                require([{k:r[k] for k in ("id","gold","direct")} for r in result]==expected,"historical ranking drift")
                metrics[name]=summarize(result);observations[name]=result
                print(name,metrics[name],flush=True)
    require(len(metrics)==8 and source_snapshot()==SNAPSHOT,"inventory/source drift");verify_pins(pins)
    deltas=[(m["candidate"]-m["direct"])/m["total"] for m in metrics.values()]
    decision=dict(macro_delta=sum(deltas)/8,worst_delta=min(deltas),diagnostic_pass=min(deltas)>=0 and sum(deltas)/8>=.01,teacher_eligible=False,promotion_eligible=False)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,protocol=protocol,selection_lock_sha256=pins[lock],metrics=metrics,observations=observations,decision=decision,
                limitations=["Previously exposed development pools; candidate descriptions available before query inference.",
                             "Background score correction is a ranking diagnostic, not a probability or calibrated acceptance policy.",
                             "No frozen ALR comparison, OOS, native deployment or gate credit."])
    write(a.out,report);print(decision,flush=True)


if __name__=="__main__":
    main()
