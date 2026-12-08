"""C150: sparse description-to-query translation model, CPU-only research.

Fixed EM learns lexical correspondences from paired training descriptions and
queries. The C133 development selection has been exposed before; no independent
evaluation, acceptance tuning, or deployment claim.
"""
from __future__ import annotations

import argparse
import math
import re
from collections import Counter, defaultdict
from pathlib import Path

import numpy as np
from sklearn.feature_extraction.text import TfidfVectorizer
from threadpoolctl import threadpool_limits

from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins
from v9_9_3_build_evidence import source_snapshot

VIEWS = ("primary", "paraphrase")
STEPS = 6
BACKGROUND = .25


def tokens(text):
    return re.findall(r"\w+", text.casefold())


class Translation:
    def __init__(self):
        self.background = {}
        self.table = {}

    def fit(self, pairs):
        pairs = [(tuple(sorted(set(tokens(d)))), Counter(tokens(q))) for d,q in pairs]
        require(bool(pairs) and all(d and q for d,q in pairs), "empty training pair")
        counts = Counter()
        initial = defaultdict(Counter)
        for desc, query in pairs:
            counts.update(query)
            for word in desc:
                initial[word].update(query)
        total = sum(counts.values())
        self.background = {w:n/total for w,n in counts.items()}
        self.table = self.normalize(initial)
        for _ in range(STEPS):
            expected = defaultdict(Counter)
            for desc, query in pairs:
                scale = (1-BACKGROUND)/len(desc)
                channels = [self.table[w] for w in desc]
                for word, count in query.items():
                    weights = [scale*channel.get(word,0.) for channel in channels]
                    denom = BACKGROUND*self.background[word] + sum(weights)
                    for d, weight in zip(desc,weights):
                        if weight:
                            expected[d][word] += count*weight/denom
            self.table = self.normalize(expected)
        return self

    @staticmethod
    def normalize(counts):
        return {d:{q:n/sum_q for q,n in row.items()} for d,row in counts.items()
                if (sum_q:=sum(row.values()))>0}

    def score(self, query, description):
        words = sorted(set(tokens(description)))
        q = tokens(query)
        if not words or not q:
            return 0.
        score = 0.
        for word in q:
            bg = self.background.get(word)
            if bg is None:
                continue
            # Unseen description words are neutral, not evidence for any class.
            mass = sum(self.table[d].get(word,0.) if d in self.table else bg for d in words)/len(words)
            score += math.log((BACKGROUND*bg+(1-BACKGROUND)*mass)/bg)
        return score/len(q)

    def artifact(self):
        return dict(background=self.background,table=self.table,steps=STEPS,background_mix=BACKGROUND)


def best(scores):
    s = np.asarray(scores,dtype=float)
    require(s.ndim==1 and len(s)>1 and np.isfinite(s).all(),"invalid scores")
    hits = np.flatnonzero(np.abs(s-s.max())<=1e-12)
    return int(hits[0]) if len(hits)==1 else None


def standardized(scores):
    s = np.asarray(scores,dtype=float)
    std = s.std()
    return (s-s.mean())/std if std>1e-12 else np.zeros_like(s)


def evaluate(model, lexical, groups):
    metrics, observations = {}, {}
    for domain in DOMAINS:
        classes = sorted((g for g in groups if g["domain"]==domain),key=lambda g:g["label"])
        rows = [r for g in classes for r in g["queries"]]
        queries = [r["text"] for r in rows]
        gold = np.repeat(np.arange(len(classes)),PER_CLASS)
        qmat = lexical.transform(queries)
        for view in VIEWS:
            desc = [g["descriptions"][view] for g in classes]
            direct = (qmat @ lexical.transform(desc).T).toarray()
            result=[]
            for i,(row,g) in enumerate(zip(rows,gold)):
                translated = np.array([model.score(row["text"],d) for d in desc])
                result.append(dict(id=row["id"],gold=int(g),direct=best(direct[i]),
                                   translation=best(translated),
                                   blend=best(standardized(direct[i])+standardized(translated))))
            name=domain+":"+view
            observations[name]=result
            metrics[name]=dict(total=len(result),**{v:sum(r[v]==r["gold"] for r in result) for v in ("direct","translation","blend")})
            print(name,metrics[name],flush=True)
    return metrics,observations


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--split",type=Path,required=True)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args()
    require(not a.work.exists() and not a.out.exists(),"output exists")
    manifest_path=a.split/"manifest.json"
    manifest=read(manifest_path)
    require(manifest["inputs"]==PINS and manifest["per_class"]==PER_CLASS and manifest["development_only"] is True and manifest["formal_qualification"] is False and manifest["promotion_eligible"] is False,"invalid split")
    require(set(manifest["files"])=={"inner-fit.json","inner-selection.json"},"invalid split inventory")
    reconstructed,_=canonical_inventory()
    canonical=canonical_role_digests(reconstructed)
    del reconstructed
    require(manifest["canonical_role_sha256"]==canonical,"noncanonical split")
    implementations={ROOT/"scripts"/n:sha(ROOT/"scripts"/n) for n in ("v9_9_3_translation_c150.py","v9_9_3_inner_split_c133.py","v9_9_3_contextual_anchors_c134.py","v9_9_3_build_evidence.py")}
    require(manifest["script_sha256"]==implementations[ROOT/"scripts/v9_9_3_inner_split_c133.py"],"split producer drift")
    pins={**implementations,**{ROOT/r:h for r,h in PINS.items()},manifest_path:sha(manifest_path),**{a.split/n:h for n,h in manifest["files"].items()}}
    verify_pins(pins)
    snapshot=source_snapshot()
    fit=verify_role_document(read(a.split/"inner-fit.json"),"inner-fit",canonical)
    pairs=[(g["descriptions"][v],q["text"]) for g in fit for q in g["queries"] for v in VIEWS]
    a.work.mkdir(parents=True,exist_ok=False)
    protocol=dict(schema=1,source_snapshot=snapshot,steps=STEPS,background_mix=BACKGROUND,
                  baseline="word unigram/bigram TF-IDF cosine",blend="fixed equal standardized scores",
                  reused_development_selection=True,criterion="no view regression and >=1pp macro improvement over lexical baseline",
                  inputs={str(k):v for k,v in pins.items()})
    pp=a.work/"protocol.json";write(pp,protocol);pins[pp]=sha(pp)
    with threadpool_limits(limits=1):
        model=Translation().fit(pairs)
        lexical=TfidfVectorizer(tokenizer=tokens,token_pattern=None,lowercase=False,ngram_range=(1,2),sublinear_tf=True)
        lexical.fit([t for pair in pairs for t in pair])
        weights=a.work/"translation.json";write(weights,model.artifact());pins[weights]=sha(weights)
        lex=a.work/"lexical.json";write(lex,dict(vocabulary=lexical.vocabulary_,idf=lexical.idf_.tolist()));pins[lex]=sha(lex)
        verify_pins(pins)
        lock=a.work/"selection-lock.json";write(lock,dict(protocol_sha256=pins[pp],translation_sha256=pins[weights],lexical_sha256=pins[lex]));pins[lock]=sha(lock)
        selection=verify_role_document(read(a.split/"inner-selection.json"),"inner-selection",canonical)
        metrics,observations=evaluate(model,lexical,selection)
    require(set(metrics)=={d+":"+v for d in DOMAINS for v in VIEWS} and source_snapshot()==snapshot,"inventory/source drift")
    verify_pins(pins)
    decisions={}
    for variant in ("translation","blend"):
        delta=[(m[variant]-m["direct"])/m["total"] for m in metrics.values()]
        decisions[variant]=dict(macro_delta=sum(delta)/len(delta),worst_delta=min(delta),diagnostic_pass=min(delta)>=0 and sum(delta)/len(delta)>=.01)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=snapshot,protocol=protocol,selection_lock_sha256=pins[lock],fit_pairs=len(pairs),
                metrics=metrics,observations=observations,decisions=decisions,
                limitations=["Previously exposed inner development selection; no protected query inference.",
                             "Lexical baseline, not frozen ALR or contextual teacher; no OOS, acceptance or Rust parity."])
    write(a.out,report)
    print(decisions,flush=True)


if __name__=="__main__":
    main()
