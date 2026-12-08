"""C158: native ALR raw-logit background reranking, research only.

Use the existing source-bound C100 Rust capture, not E5 or a Python encoder.
Reference queries and evaluated queries come from disjoint train-only classes.
"""
from __future__ import annotations

import argparse
import json
import subprocess
from pathlib import Path
import numpy as np

from v9_9_3_candidate_background_c157 import FLOOR,K
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_contextual_translation_replication_c154 import partition,MANIFEST_SHA
from v9_9_3_contextual_anchors_c134 import read,write,sha,require,verify_pins,VIEWS
from v9_9_3_inner_split_c133 import ROOT,PINS,DOMAINS,PER_CLASS,canonical_inventory,canonical_role_digests,verify_role_document
from v9_9_3_lexical_anchor_c97 import FROZEN
from v9_9_3_translation_c150 import best
from v9_9_3_build_evidence import source_snapshot

C157_SHA="a45835795c956a9dde0a3508606ea75498834109aa73679f1f829175a50cbb4c"


def rerank(scores, order, mean, scale):
    s,m,d=map(lambda a:np.asarray(a,dtype=np.float64),(scores,mean,scale))
    require(s.ndim==1 and s.shape==m.shape==d.shape and len(s)>K and all(np.isfinite(v).all() for v in (s,m,d)) and (d>=FLOOR).all(),"invalid scores")
    require(len(order)==len(s) and sorted(order)==list(range(len(s))),"invalid native order")
    shortlist=list(order[:K])
    if abs(s[order[K-1]]-s[order[K]])<=1e-12:
        return order[0],"boundary_tie"
    z=(s[shortlist]-m[shortlist])/d[shortlist]
    winner=best(z)
    return (shortlist[winner] if winner is not None else None),"corrected"


def inventory(roles,previous):
    reference=[];selection=[]
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for d in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==d),key=lambda g:g["label"])
            fit=[r for g in roles["inner-fit"] if g["domain"]==d for r in g["queries"]]
            for view in VIEWS:
                name=pool+":"+d+":"+view
                candidates=[g["descriptions"][view] for g in classes]
                for r in fit:
                    reference.append(dict(id=name+":ref:"+r["id"],view=name,query=r["text"],candidates=candidates))
                for i,g in enumerate(classes):
                    for r in g["queries"]:
                        selection.append(dict(id=name+":eval:"+r["id"],view=name,query=r["text"],candidates=candidates,gold=i))
    return reference,selection


def capture(probe,artifact,work,name,documents,rows,pins):
    path=work/(name+"-inventory.json")
    write(path,dict(train_documents=documents,groups=[{k:r[k] for k in ("id","query","candidates")} for r in rows]))
    pins[path]=sha(path);verify_pins(pins)
    argv=[str(probe),str(artifact),str(path)]
    result=subprocess.run(argv,cwd=ROOT,capture_output=True,encoding="utf8",errors="strict",timeout=900)
    log=work/(name+".log");write(log,dict(argv=argv,exit_code=result.returncode,stderr=result.stderr));pins[log]=sha(log)
    require(result.returncode==0,"native capture failed")
    data=json.loads(result.stdout)
    require(data["source_snapshot"]==SNAPSHOT and data["artifact_sha256"]==FROZEN and data["inventory_sha256"]==pins[path] and data["policy_sha256"] is None,"native capture identity mismatch")
    require(data["idf_documents"]==len(documents) and data["idf_vocabulary"]>0,"training document mismatch")
    require([o["id"] for o in data["rows"]]==[r["id"] for r in rows],"capture row mismatch")
    for r,o in zip(rows,data["rows"]):
        n=len(r["candidates"])
        require(sorted(o["runtime_rank"])==list(range(n)) and len(o["runtime_scores"])==n and np.isfinite(o["runtime_scores"]).all(),"invalid native ranking")
    cp=work/(name+"-capture.json");write(cp,data);pins[cp]=sha(cp)
    verify_pins(pins);return data["rows"]


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--probe",type=Path,required=True);p.add_argument("--work",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    artifact=ROOT/"models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1"
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    previous_path=ROOT/"data/audit/v9/v9.9.3/candidate-background-c157.json"
    require(sha(mp)==MANIFEST_SHA and sha(previous_path)==C157_SHA and sha(artifact)==FROZEN,"historical drift")
    manifest=read(mp)
    probe=a.probe.resolve()
    pins={mp:MANIFEST_SHA,previous_path:C157_SHA,artifact:FROZEN,probe:sha(probe),
          **{split/n:h for n,h in manifest["files"].items()},**{ROOT/r:h for r,h in PINS.items()}}
    for name in ("v9_9_3_native_background_c158.py","v9_9_3_candidate_background_c157.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_inner_split_c133.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        f=ROOT/"scripts"/name;pins[f]=sha(f)
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous)
    documents=[r["text"] for g in roles["inner-fit"] for r in g["queries"]]
    refs,evals=inventory(roles,previous)
    require(len(documents)==1328 and len(refs)==5312 and len(evals)==1728,"invalid development inventory")
    require(not {r["query"] for r in refs}&{r["query"] for r in evals},"reference query overlap")
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,k=K,scale_floor=FLOOR,
                  native_memory_mode="F32Dequantized (C100 capture)",rule="native runtime top3, raw logit background z-score, boundary tie retains native top1",
                  criterion="all eight views nonregressing and macro gain >=1pp",exposed_development_only=True,inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    print("Capturing reference groups:",len(refs),flush=True)
    raw=capture(probe,artifact,a.work,"reference",documents,refs,pins)
    stats={}
    for view in sorted({r["view"] for r in refs}):
        scores=np.array([o["runtime_scores"] for r,o in zip(refs,raw) if r["view"]==view])
        stats[view]=dict(mean=scores.mean(axis=0).tolist(),scale=np.maximum(scores.std(axis=0),FLOOR).tolist(),reference_rows=len(scores))
    wp=a.work/"background.json";write(wp,stats);pins[wp]=sha(wp)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],background_sha256=pins[wp],reference_capture_sha256=pins[a.work/"reference-capture.json"]));pins[lock]=sha(lock)
    verify_pins(pins)
    print("Reference statistics locked; capturing evaluation groups:",len(evals),flush=True)
    raw=capture(probe,artifact,a.work,"selection",documents,evals,pins)
    metrics={};observations={}
    for r,o in zip(evals,raw):
        view=r["view"];s=stats[view];order=o["runtime_rank"];gold=r["gold"]
        prediction,status=rerank(o["runtime_scores"],order,s["mean"],s["scale"])
        row=dict(id=r["id"],gold=gold,direct=order[0],candidate=prediction,shortlist=order[:K],status=status)
        observations.setdefault(view,[]).append(row)
    for view,rows in observations.items():
        m=dict(total=len(rows),direct=sum(r["direct"]==r["gold"] for r in rows),candidate=sum(r["candidate"]==r["gold"] for r in rows),
               rescued=sum(r["direct"]!=r["gold"] and r["candidate"]==r["gold"] for r in rows),
               regressed=sum(r["direct"]==r["gold"] and r["candidate"]!=r["gold"] for r in rows),
               gold_in_top3=sum(r["gold"] in r["shortlist"] for r in rows))
        metrics[view]=m;print(view,m,flush=True)
    require(len(metrics)==8 and source_snapshot()==SNAPSHOT,"inventory/source drift");verify_pins(pins)
    delta=[(m["candidate"]-m["direct"])/m["total"] for m in metrics.values()]
    decision=dict(macro_delta=sum(delta)/8,worst_delta=min(delta),diagnostic_pass=min(delta)>=0 and sum(delta)/8>=.01,promotion_eligible=False)
    write(a.out,dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=SNAPSHOT,
                     protocol=protocol,selection_lock_sha256=pins[lock],metrics=metrics,observations=observations,decision=decision,
                     limitations=["Frozen native candidate has seen these registered training classes during original development; not unseen generalization.",
                                  "C100 F32 research capture, not minimal serving profile or new native verifier integration.",
                                  "Ranking-only correction; no OOS or acceptance policy change or gate credit."]))
    print(decision,flush=True)


if __name__=="__main__":
    main()
