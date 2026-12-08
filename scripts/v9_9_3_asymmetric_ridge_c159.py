"""C159: class-disjoint asymmetric lexical ridge representation.

Fresh fit only, no frozen model, external teacher or protected evaluation.
Two previously exposed development pools are diagnostic, not independent.
"""
from __future__ import annotations

import argparse
from pathlib import Path
import numpy as np
from scipy import sparse
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.preprocessing import normalize

from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins, VIEWS
from v9_9_3_contextual_translation_replication_c154 import partition, MANIFEST_SHA
from v9_9_3_contextual_translation_c153 import SNAPSHOT
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_translation_c150 import best, standardized
from v9_9_3_build_evidence import source_snapshot

C158_SHA="5915f73ca08e697e72cdc803e47707b056d428e53881166c0e9ec8433e5510f0"
RIDGE=.5
RESIDUAL=.5


class Lexical:
    def __init__(self):
        self.word=TfidfVectorizer(ngram_range=(1,2),token_pattern=r"(?u)\b\w+\b",sublinear_tf=True,min_df=2)
        self.char=TfidfVectorizer(analyzer="char_wb",ngram_range=(3,5),sublinear_tf=True,min_df=2)

    def fit(self,texts):
        self.word.fit(texts);self.char.fit(texts)
        return self

    def encode(self,texts):
        return normalize(sparse.hstack((self.word.transform(texts),self.char.transform(texts)),format="csr"))


def solve_ridge(anchors):
    """Dual inverse on the small class Gram matrix, no dense vocabulary matrix."""
    require(anchors.ndim==2 and anchors.shape[0]>1,"invalid anchors")
    gram=(anchors@anchors.T).toarray()
    require(np.isfinite(gram).all(),"nonfinite anchors")
    return np.linalg.solve(gram+RIDGE*np.eye(len(gram)),np.eye(len(gram)))


def transferred(q,c,qa,da,inverse):
    # q -> query prototypes -> regularized description prototypes -> candidates.
    # Normalize the reconstructed vector via its Gram norm, without materializing it.
    coefficients=(q@qa.T).toarray()@inverse
    gram=(da@da.T).toarray()
    norms=np.sqrt(np.maximum(np.einsum("ij,jk,ik->i",coefficients,gram,coefficients),0.))
    numerator=coefficients@(da@c.T).toarray()
    return np.divide(numerator,norms[:,None],out=np.zeros_like(numerator),where=norms[:,None]>1e-12)


def predict(direct,transfer):
    d,t=np.asarray(direct),np.asarray(transfer)
    require(d.ndim==1 and d.shape==t.shape and len(d)>1 and np.isfinite(d).all() and np.isfinite(t).all(),"invalid scores")
    return dict(direct=best(d),ridge=best(t),hybrid=best(standardized(d)+RESIDUAL*standardized(t)))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--work",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    require(source_snapshot()==SNAPSHOT,"source drift")
    split=ROOT/"target/c133-inner-split";mp=split/"manifest.json"
    prior=ROOT/"data/audit/v9/v9.9.3/native-background-c158.json"
    require(sha(mp)==MANIFEST_SHA and sha(prior)==C158_SHA,"historical drift")
    manifest=read(mp)
    pins={mp:MANIFEST_SHA,prior:C158_SHA,**{split/n:h for n,h in manifest["files"].items()},**{ROOT/r:h for r,h in PINS.items()}}
    for name in ("v9_9_3_asymmetric_ridge_c159.py","v9_9_3_contextual_translation_replication_c154.py","v9_9_3_contextual_translation_c153.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_inner_split_c133.py","v9_9_3_translation_c150.py","v9_9_3_translation_binary_c151.py","v9_9_3_lexical_anchor_c97.py","v9_9_3_contrastive_surfaces_c131.py","v9_9_3_build_evidence.py"):
        path=ROOT/"scripts"/name;pins[path]=sha(path)
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data)
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    previous={r:verify_role_document(read(split/(r+".json")),r,canonical) for r in ("inner-fit","inner-selection")}
    roles=partition(previous);fit=roles["inner-fit"]
    require(len(fit)==83 and len(roles["inner-selection"])==len(previous["inner-selection"])==27,"class inventory drift")
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=SNAPSHOT,ridge=RIDGE,residual=RESIDUAL,
                  features="equal L2 word unigram/bigram and character 3-5 TF-IDF",
                  mapping="dual ridge from class-balanced query prototypes to paired-description prototypes",
                  criterion="all eight views nonregressing and macro gain >=1pp over direct lexical",
                  exposed_development_only=True,inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    texts=[r["text"] for g in fit for r in g["queries"]]+[g["descriptions"][v] for g in fit for v in VIEWS]
    lexical=Lexical().fit(texts)
    qa=normalize(sparse.vstack([sparse.csr_matrix(lexical.encode([r["text"] for r in g["queries"]]).mean(axis=0)) for g in fit],format="csr"))
    da=normalize(sparse.vstack([sparse.csr_matrix(lexical.encode([g["descriptions"][v] for v in VIEWS]).mean(axis=0)) for g in fit],format="csr"))
    inv=solve_ridge(qa)
    for name,matrix in (("query-anchors",qa),("description-anchors",da)):
        path=a.work/(name+".npz");sparse.save_npz(path,matrix);pins[path]=sha(path)
    ip=a.work/"inverse.npy";np.save(ip,inv,allow_pickle=False);pins[ip]=sha(ip)
    vp=a.work/"vectorizers.json";write(vp,{n:dict(vocabulary=v.vocabulary_,idf=v.idf_.tolist()) for n,v in (("word",lexical.word),("char",lexical.char))});pins[vp]=sha(vp)
    verify_pins(pins)
    lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],artifacts={p.name:h for p,h in pins.items() if p.parent==a.work}));pins[lock]=sha(lock)
    print("Fit classes:",len(fit),"feature dimensions:",qa.shape[1],flush=True)
    metrics={};observations={}
    for pool,groups in (("c133",previous["inner-selection"]),("c154",roles["inner-selection"])):
        for domain in DOMAINS:
            classes=sorted((g for g in groups if g["domain"]==domain),key=lambda g:g["label"])
            rows=[r for g in classes for r in g["queries"]]
            q=lexical.encode([r["text"] for r in rows])
            gold=np.repeat(np.arange(len(classes)),PER_CLASS)
            for view in VIEWS:
                c=lexical.encode([g["descriptions"][view] for g in classes])
                direct=(q@c.T).toarray();transfer=transferred(q,c,qa,da,inv)
                result=[dict(id=r["id"],gold=int(g),**predict(d,t)) for r,g,d,t in zip(rows,gold,direct,transfer)]
                name=pool+":"+domain+":"+view
                metrics[name]=dict(total=len(result),**{k:sum(r[k]==r["gold"] for r in result) for k in ("direct","ridge","hybrid")})
                observations[name]=result;print(name,metrics[name],flush=True)
    require(len(metrics)==8 and source_snapshot()==SNAPSHOT,"inventory/source drift");verify_pins(pins)
    decisions={}
    for variant in ("ridge","hybrid"):
        delta=[(m[variant]-m["direct"])/m["total"] for m in metrics.values()]
        decisions[variant]=dict(macro_delta=sum(delta)/8,worst_delta=min(delta),diagnostic_pass=min(delta)>=0 and sum(delta)/8>=.01,promotion_eligible=False)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=SNAPSHOT,
                protocol=protocol,selection_lock_sha256=pins[lock],fit_classes=len(fit),feature_dimensions=qa.shape[1],
                metrics=metrics,observations=observations,decisions=decisions,
                limitations=["No frozen model or external teacher used. Both holdout pools previously exposed in research.",
                             "Lexical reference only, not a comparison against the original ALR or E5; no Rust parity, OOS or acceptance evidence."])
    write(a.out,report);print(decisions,flush=True)


if __name__=="__main__":
    main()
