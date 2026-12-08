"""C153: fixed contextual/lexical translation fusion diagnostic.

No fit, threshold selection, protected evaluation, or production admission.
The C133 development selection has been exposed in prior experiments.
"""
from __future__ import annotations

import argparse
from pathlib import Path

import numpy as np

from v9_9_3_translation_c150 import Translation, best, standardized
from v9_9_3_translation_binary_c151 import unpack
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, unit, VIEWS
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_build_evidence import source_snapshot

SNAPSHOT = "39110626f7bbd8a7f4996365912ffdbea6fcf9194fc0beec2ffcc654636e39c2"
ARTIFACT_SHA = "390e3aaa4df285dc912bf52396a0dc074a8a21308da0d22855a6e1a98361987d"
ANCHOR_REPORT_SHA = "c9830d3622de263a7299f8b2c0f559c3918c67a4c2c8da27b9ce690aa57df65b"
TRANSLATION_REPORT_SHA = "f5bc33b034032780115096c0318c7d1870e2cdee63c8e24c6869945c397edd78"
RESIDUAL = .25


def fused(contextual, lexical):
    c, l = np.asarray(contextual,dtype=np.float64), np.asarray(lexical,dtype=np.float64)
    require(c.ndim==1 and c.shape==l.shape and len(c)>1 and np.isfinite(c).all() and np.isfinite(l).all(),"invalid score vectors")
    # Fixed bounded contribution: no fitting or tuning on exposed selection.
    # A degenerate lexical channel supplies no evidence.
    return standardized(c) + RESIDUAL * np.clip(standardized(l),-3.,3.)


def row_result(contextual, lexical, gold):
    require(type(gold) is int and 0<=gold<len(contextual),"invalid gold index")
    return dict(gold=gold,direct=best(contextual),translation=best(lexical),fusion=best(fused(contextual,lexical)))


def summarize(rows):
    require(bool(rows),"empty view")
    result=dict(total=len(rows))
    for name in ("direct","translation","fusion"):
        result[name]=sum(r[name]==r["gold"] for r in rows)
    result["rescued"]=sum(r["direct"]!=r["gold"] and r["fusion"]==r["gold"] for r in rows)
    result["regressed"]=sum(r["direct"]==r["gold"] and r["fusion"]!=r["gold"] for r in rows)
    return result


def main():
    from v9_9_3_contextual_screen_c132 import MODEL, Teacher, verify_manifest
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    artifact=ROOT/"target/c151-translation-binary/translation.alrlt"
    historical=ROOT/"data/audit/v9/v9.9.3/contextual-anchors-c134.json"
    translation_report=ROOT/"data/audit/v9/v9.9.3/translation-c150.json"
    split=ROOT/"target/c133-inner-split"
    manifest_path=split/"manifest.json";manifest=read(manifest_path)
    require(manifest["inputs"]==PINS and manifest["per_class"]==PER_CLASS,"split inventory drift")
    canonical_data,_=canonical_inventory();canonical=canonical_role_digests(canonical_data);del canonical_data
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    pins={artifact:ARTIFACT_SHA,historical:ANCHOR_REPORT_SHA,translation_report:TRANSLATION_REPORT_SHA,
          manifest_path:sha(manifest_path),**{split/n:h for n,h in manifest["files"].items()},
          **{ROOT/r:h for r,h in PINS.items()},**verify_manifest(MODEL)}
    for name in ("v9_9_3_contextual_translation_c153.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_contextual_screen_c132.py","v9_9_3_inner_split_c133.py","v9_9_3_contrastive_surfaces_c131.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    verify_pins(pins)
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,residual=RESIDUAL,clip=3.,
                  formula="z(contextual)+0.25*clip(z(translation),-3,3)",
                  criterion="no per-view regression and >=1pp macro improvement over direct E5",
                  reused_development_selection=True,inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],translation_sha256=ARTIFACT_SHA));pins[lock]=sha(lock)
    model=Translation();weights=unpack(artifact.read_bytes());model.background=weights["background"];model.table=weights["table"]
    teacher=Teacher(MODEL)
    selection=verify_role_document(read(split/"inner-selection.json"),"inner-selection",canonical)
    history=read(historical)["metrics"]; prior=read(translation_report)["observations"]
    metrics={};observations={}
    for domain in DOMAINS:
        classes=sorted((g for g in selection if g["domain"]==domain),key=lambda g:g["label"])
        rows=[r for g in classes for r in g["queries"]]
        q=unit(teacher.embed([r["text"] for r in rows],"query: ").numpy())
        gold=np.repeat(np.arange(len(classes)),PER_CLASS)
        for view in VIEWS:
            desc=[g["descriptions"][view] for g in classes]
            c=unit(teacher.embed(desc,"passage: ").numpy())
            direct=q@c.T
            name=domain+":"+view
            result=[dict(id=r["id"],**row_result(s,[model.score(r["text"],d) for d in desc],int(g))) for r,g,s in zip(rows,gold,direct)]
            require([{k:r[k] for k in ("id","gold","translation")} for r in result]==[{k:r[k] for k in ("id","gold","translation")} for r in prior[name]],"translation parity drift")
            m=summarize(result)
            require(m["direct"]==history[name]["direct"]["correct"] and m["total"]==history[name]["direct"]["total"],"contextual baseline drift")
            metrics[name]=m;observations[name]=result
            print(name,m,flush=True)
    require(set(metrics)=={d+":"+v for d in DOMAINS for v in VIEWS} and source_snapshot()==SNAPSHOT,"inventory/source drift")
    verify_pins(pins)
    deltas=[(m["fusion"]-m["direct"])/m["total"] for m in metrics.values()]
    decision=dict(macro_delta=sum(deltas)/4,worst_delta=min(deltas),diagnostic_pass=min(deltas)>=0 and sum(deltas)/4>=.01,teacher_eligible=False,promotion_eligible=False)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,protocol=protocol,selection_lock_sha256=pins[lock],metrics=metrics,observations=observations,decision=decision,
                limitations=["Previously exposed C133 development split, fixed diagnostic only.","Offline E5 comparator, not approved teacher or production runtime.","No OOS, independent evaluation, frozen ALR gain or gate credit."])
    write(a.out,report);print(decision,flush=True)


if __name__=="__main__":
    main()
