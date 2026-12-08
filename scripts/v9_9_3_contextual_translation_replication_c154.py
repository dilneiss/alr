"""C154: fixed C153 fusion replication on a disjoint development class pool.

The original C133 selection is excluded entirely. New selection classes were
previously training classes, so this is not independent or protected evaluation.
"""
from __future__ import annotations

import argparse
from pathlib import Path

import numpy as np

from v9_9_3_contextual_translation_c153 import SNAPSHOT, RESIDUAL, row_result, summarize
from v9_9_3_translation_c150 import Translation
from v9_9_3_translation_binary_c151 import pack, unpack
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, unit, VIEWS
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document, digest, validate
from v9_9_3_build_evidence import source_snapshot

SALT = "alr-v9.9.3-c154-replication-v1"
HOLDOUT = {"banking77":9,"clinc150":18}
C153_SHA = "a8dac7f0c050c57eb0b6b0a53033392031219e80ad0c6861d7de1296546d93fa"
MANIFEST_SHA = "a43cae81003d596986b8ec2e239c550cb3731779ea8d62d38ca84bd25073e8a3"


def partition(previous, holdout=HOLDOUT):
    require(set(holdout)==set(DOMAINS),"incomplete domain counts")
    validate(previous)
    fit, selection = [], []
    for domain in DOMAINS:
        groups = [g for g in previous["inner-fit"] if g["domain"]==domain]
        groups.sort(key=lambda g:(digest([SALT,domain,g["label"]]),g["label"]))
        n=holdout[domain]
        require(type(n) is int and 2<=n<len(groups)-1,"invalid holdout size")
        selection.extend(groups[:n]);fit.extend(groups[n:])
    roles={"inner-fit":sorted(fit,key=lambda g:(g["domain"],g["label"])),
           "inner-selection":sorted(selection,key=lambda g:(g["domain"],g["label"]))}
    validate(roles)
    identity=lambda groups:{(g["domain"],g["label"]) for g in groups}
    require(identity(fit)|identity(selection)==identity(previous["inner-fit"]),"incomplete replication partition")
    require(not (identity(fit)|identity(selection)) & identity(previous["inner-selection"]),"old selection leaked")
    return roles


def decision(metrics):
    require(set(metrics)=={d+":"+v for d in DOMAINS for v in VIEWS},"incomplete views")
    deltas=[(m["fusion"]-m["direct"])/m["total"] for m in metrics.values()]
    return dict(macro_delta=sum(deltas)/4,worst_delta=min(deltas),
                diagnostic_pass=min(deltas)>=0 and sum(deltas)/4>=.01,
                teacher_eligible=False,promotion_eligible=False)


def main():
    from v9_9_3_contextual_screen_c132 import MODEL, Teacher, verify_manifest
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT and RESIDUAL==.25,"source or fusion drift")
    split=ROOT/"target/c133-inner-split"
    manifest_path=split/"manifest.json"
    prior_path=ROOT/"data/audit/v9/v9.9.3/contextual-translation-c153.json"
    require(sha(manifest_path)==MANIFEST_SHA and sha(prior_path)==C153_SHA,"historical drift")
    manifest=read(manifest_path);prior=read(prior_path)
    require(prior["protocol"]["residual"]==RESIDUAL and prior["protocol"]["clip"]==3. and prior["decision"]["diagnostic_pass"] is True,"prior protocol mismatch")
    pins={manifest_path:MANIFEST_SHA,prior_path:C153_SHA,**{split/n:h for n,h in manifest["files"].items()},**{ROOT/r:h for r,h in PINS.items()},**verify_manifest(MODEL)}
    for name in ("v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_contextual_screen_c132.py","v9_9_3_inner_split_c133.py","v9_9_3_contrastive_surfaces_c131.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    # The exact previous fusion and training implementation must be retained.
    for name in ("v9_9_3_contextual_translation_c153.py","v9_9_3_translation_c150.py"):
        path=ROOT/"scripts"/name
        require(prior["protocol"]["inputs"].get(str(path))==pins[path],"previous implementation drift")
    verify_pins(pins)
    canonical_data,_=canonical_inventory();canonical=canonical_role_digests(canonical_data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={role:verify_role_document(read(split/(role+".json")),role,canonical) for role in ("inner-fit","inner-selection")}
    roles=partition(previous)
    counts={role:{d:sum(g["domain"]==d for g in groups) for d in DOMAINS} for role,groups in roles.items()}
    require(counts=={"inner-fit":{"banking77":29,"clinc150":54},"inner-selection":HOLDOUT},"unexpected class inventory")
    a.work.mkdir(parents=True,exist_ok=False)
    exposure=dict(schema=1,development_only=True,independent=False,
                  previous_selection_excluded=True,
                  history="All new selection classes were C133 fit classes and may have been used by earlier research; teacher pretraining overlap is unknown.",
                  classes={role:[dict(domain=g["domain"],label=g["label"],query_ids=[r["id"] for r in g["queries"]]) for g in groups] for role,groups in roles.items()},
                  excluded_prior_selection=[dict(domain=g["domain"],label=g["label"]) for g in previous["inner-selection"]])
    ep=a.work/"exposure.json";write(ep,exposure);pins[ep]=sha(ep)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,salt=SALT,holdout=HOLDOUT,counts=counts,
                  residual=RESIDUAL,clip=3.,formula=prior["protocol"]["formula"],
                  criterion=prior["protocol"]["criterion"],exposure_sha256=pins[ep],
                  inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    pairs=[(g["descriptions"][v],r["text"]) for g in roles["inner-fit"] for r in g["queries"] for v in VIEWS]
    model=Translation().fit(pairs)
    binary=pack(model.artifact())
    artifact=a.work/"translation.alrlt"
    with artifact.open("xb") as stream:stream.write(binary)
    weights=unpack(binary);model.background=weights["background"];model.table=weights["table"]
    pins[artifact]=sha(artifact)
    verify_pins(pins)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],translation_sha256=pins[artifact],exposure_sha256=pins[ep]));pins[lock]=sha(lock)
    print("Fit pairs:",len(pairs),"class counts:",counts,flush=True)
    teacher=Teacher(MODEL)
    metrics={};observations={}
    for domain in DOMAINS:
        classes=[g for g in roles["inner-selection"] if g["domain"]==domain]
        rows=[r for g in classes for r in g["queries"]]
        q=unit(teacher.embed([r["text"] for r in rows],"query: ").numpy())
        gold=np.repeat(np.arange(len(classes)),PER_CLASS)
        for view in VIEWS:
            desc=[g["descriptions"][view] for g in classes]
            c=unit(teacher.embed(desc,"passage: ").numpy())
            direct=q@c.T
            name=domain+":"+view
            result=[dict(id=r["id"],**row_result(s,[model.score(r["text"],d) for d in desc],int(g))) for r,g,s in zip(rows,gold,direct)]
            metrics[name]=summarize(result);observations[name]=result
            print(name,metrics[name],flush=True)
    require(source_snapshot()==SNAPSHOT,"source drift");verify_pins(pins)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,protocol=protocol,selection_lock_sha256=pins[lock],fit_pairs=len(pairs),
                metrics=metrics,observations=observations,decision=decision(metrics),
                limitations=["Distinct selection classes and fresh lexical fit, but all classes previously exposed as training data.",
                             "No registered protected evaluation, OOS or acceptance measurement, no frozen ALR comparison or gate credit."])
    write(a.out,report);print(report["decision"],flush=True)


if __name__=="__main__":
    main()
