#!/usr/bin/env python3
"""Round 53: induce auditable predicate/argument graph templates from UD.

This is a symbolic learning diagnostic, independent of neural encoders.
At inference the model receives only surface tokens, not gold tags, heads,
lemmas, or semantic answers. Training annotations induce token classes and
contextual role constraints. Unknown/ambiguous patterns abstain. Official
test data and main Decisions evaluation data are never read.
"""
from __future__ import annotations

import argparse
import collections
import hashlib
import json
from pathlib import Path

from v9_9_3_prepare_ud_roles_round51 import ROOT, OUT, SOURCES, ROLE_LABELS, sha

MANIFEST_SHA = "87693a650c559a0df61fa13d2603c517931689c1d9ae230f434ea8ed6ac6b0ee"
FROZEN51_SHA = "989bb8807b07b5969c79a0a90f43c04c6ae5df5803bd715152061e287c0d463e"
ROUND52_SHA = "2b148ba223b2cc4bf0b02e1107db24fde03cee6e3781a920e087c7bf868a0e7f"
RADII = (6, 4, 3)
MIN_TEMPLATE_SUPPORT = 3
MIN_SUFFIX_TYPES = 8
FUNCTION = {"ADP", "AUX", "CCONJ", "DET", "PART", "PRON", "SCONJ", "PUNCT"}


def checked(path, expected):
    data = path.read_bytes()
    if sha(data) != expected:
        raise ValueError("Identity mismatch: " + path.name)
    return data


def cls(pos, token):
    if pos in FUNCTION:
        return pos + ":" + token.casefold()
    return {"NOUN": "N", "PROPN": "N", "VERB": "V", "ADJ": "ADJ",
            "ADV": "ADV", "NUM": "NUM", "INTJ": "INTJ"}.get(pos, "?")


def suffixes(token):
    word = token.casefold()
    if word.isalpha():
        return [word[-n:] for n in (5, 4, 3) if len(word) > n]
    return []


class InducedGraph:
    def __init__(self):
        self.lexicon = {}
        self.suffixes = {}
        self.complete = {}
        self.local = {}

    def classes(self, words):
        result = []
        for word in words:
            key = word.casefold()
            if key in self.lexicon:
                result.append(self.lexicon[key])
            else:
                # Longest unanimous learned suffix, not a gold POS tag.
                result.append(next((self.suffixes[s] for s in suffixes(word)
                                    if s in self.suffixes), "?"))
        return tuple(result)

    def fit(self, rows):
        types = collections.defaultdict(set)
        for row in rows:
            for word, pos in zip(row["forms"], row["pos"], strict=True):
                types[word.casefold()].add(cls(pos, word))
        # Preserve ambiguity instead of resolving it by lexical frequency.
        self.lexicon = {word: next(iter(labels)) if len(labels) == 1 else "?"
                        for word, labels in sorted(types.items())}
        suffix_types = collections.defaultdict(set)
        suffix_labels = collections.defaultdict(set)
        for word, labels in types.items():
            for s in suffixes(word):
                suffix_types[s].add(word)
                suffix_labels[s].update(labels)
        self.suffixes = {
            s: next(iter(labels)) for s, labels in sorted(suffix_labels.items())
            if len(suffix_types[s]) >= MIN_SUFFIX_TYPES and len(labels) == 1
            and next(iter(labels)) in {"N", "V", "ADJ", "ADV"}
        }
        full = collections.defaultdict(dict)
        local = collections.defaultdict(dict)
        for row in rows:
            words = row["forms"]
            c = self.classes(words)
            graph = frozenset((i, h-1, l) for i, (h, l) in enumerate(zip(row["heads"], row["labels"], strict=True))
                              if h > 0 and l in ROLE_LABELS and row["pos"][h-1] == "VERB")
            identity = row["text_sha256"]
            if "?" not in c and "V" in c:
                full[c][identity] = graph
            for head, category in enumerate(c):
                if category != "V":
                    continue
                for radius in RADII:
                    lo, hi = max(0, head-radius), min(len(c), head+radius+1)
                    span = c[lo:hi]
                    if "?" in span:
                        continue
                    key = (radius, head-lo, lo == 0, hi == len(c), span)
                    # Empty role observations are negative examples. The
                    # intersection cannot inherit an unobserved role edge.
                    edges = frozenset((i-head, l) for i,h,l in graph
                                      if h == head and lo <= i < hi)
                    local[key][(identity, head)] = edges
        for key, cases in full.items():
            if len(cases) >= MIN_TEMPLATE_SUPPORT and len(set(cases.values())) == 1:
                self.complete[key] = (len(cases), next(iter(cases.values())))
        for key, cases in local.items():
            if len(cases) >= MIN_TEMPLATE_SUPPORT:
                common = frozenset.intersection(*cases.values())
                if common:
                    self.local[key] = (len(cases), common)
        return self

    def infer(self, words):
        c = self.classes(words)
        complete = self.complete.get(c)
        if complete is not None:
            return sorted(complete[1]), "complete"
        candidates = collections.defaultdict(set)
        for head, category in enumerate(c):
            if category != "V":
                continue
            for radius in RADII:
                lo, hi = max(0, head-radius), min(len(c), head+radius+1)
                entry = self.local.get((radius, head-lo, lo==0, hi==len(c), c[lo:hi]))
                if entry is not None:
                    for delta, role in entry[1]:
                        dep = head + delta
                        if 0 <= dep < len(c) and dep != head:
                            candidates[dep].add((head, role))
                    break
        # A dependent with competing heads or labels is unresolved, not
        # silently attached to the nearest or most frequent predicate.
        return sorted((dep, head, role) for dep, edges in candidates.items()
                      if len(edges) == 1 for head, role in edges), "local"

    def artifact(self):
        return {
            "lexicon": self.lexicon, "suffixes": self.suffixes,
            "complete": [[list(k), n, sorted(v)] for k, (n,v) in sorted(self.complete.items())],
            "local": [[list(k), n, sorted(v)] for k, (n,v) in sorted(self.local.items())],
        }


def graph_of(row):
    return {(i,h-1,l) for i,(h,l) in enumerate(zip(row["heads"],row["labels"],strict=True))
            if h>0 and l in ROLE_LABELS}


def report(rows, model, baselines, withheld):
    counts = collections.defaultdict(collections.Counter)
    detail = []
    for i,row in enumerate(rows):
        gold=graph_of(row)
        pred, mode=model.infer(row["forms"])
        pred=set(pred)
        variants={"induced":pred}
        old=graph_of(baselines[i])
        # A nonconflicting proposal can extend an existing graph. It cannot
        # replace an accepted role on the same dependent without adjudication.
        occupied={d for d,_,_ in old}
        added={edge for edge in pred if edge[0] not in occupied}
        variants["round51"]=old
        variants["additive"]=old|added
        variants["agreement"]=old&pred
        novelty={g for g in gold if row["lemmas"][g[1]] in withheld}
        for name, graph in variants.items():
            c=counts[name]
            c["gold"]+=len(gold);c["predicted"]+=len(graph)
            c["correct"]+=len(gold&graph)
            c["correct_unseen"]+=len(novelty&graph);c["gold_unseen"]+=len(novelty)
            c["frames_with_predictions"]+=bool(graph)
            c["exact_nonempty_graph"]+=bool(gold) and graph==gold
            c["new_correct"]+=len((graph-old)&gold)
            c["lost_correct"]+=len((old-graph)&gold)
            c["new_wrong"]+=len((graph-old)-gold)
        detail.append(dict(id=row["id"],forms=row["forms"],mode=mode,
                           gold=sorted(gold),predicted=sorted(pred),
                           baseline=sorted(old),added=sorted(added),
                           correct_additions=sorted(added&gold),incorrect_additions=sorted(added-gold)))
    result={}
    for k,v in counts.items():
        result[k]=dict(v,precision=v["correct"]/max(1,v["predicted"]),
            recall=v["correct"]/max(1,v["gold"]),
            f1=2*v["correct"]/max(1,v["gold"]+v["predicted"]),
            unseen_recall=v["correct_unseen"]/max(1,v["gold_unseen"]))
    return result,detail


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.parse_args()
    manifest=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    baseline_path=ROOT/"target/round51/role-heads/frozen.json"
    baseline=json.loads(checked(baseline_path,FROZEN51_SHA))
    old_path=ROOT/"target/round51/role-heads/observations.json"
    old=json.loads(old_path.read_bytes())[baseline["selected"]]
    # Read only the prior development graph report, not official test rows.
    r52=json.loads(checked(ROOT/"target/round52/joint-graph/results.json",ROUND52_SHA))
    if r52["selected"] is not None:
        raise ValueError("Unexpected prior selection")
    output=ROOT/"target/round53/induced-graph"
    output.mkdir(parents=True,exist_ok=False)
    metrics={};observations={};artifacts={}
    for lang in SOURCES:
        def load(part):
            name=lang+"_"+part
            return [json.loads(x) for x in checked(OUT/f"{lang}-{part}.jsonl",manifest["partitions"][name]["sha256"]).splitlines()]
        train=load("train")
        withheld=set(manifest["partitions"][lang+"_withheld_lemmas"])
        if any(set(row["verb_lemmas"])&withheld for row in train):
            raise ValueError("Predicate-family contamination")
        learned=InducedGraph().fit(train)
        path=output/(lang+"-grammar.json")
        with path.open("x",encoding="utf-8") as f:json.dump(learned.artifact(),f,ensure_ascii=False,sort_keys=True)
        artifacts[lang]={"sha256":sha(path.read_bytes()),"training_rows":len(train),
            "lexical_types":len(learned.lexicon),"suffix_rules":len(learned.suffixes),
            "complete_templates":len(learned.complete),"local_templates":len(learned.local)}
        for part in ("dev_seen","dev_unseen"):
            name=lang+"_"+part
            rows=load(part)
            prior=old[name]
            if [r["id"] for r in rows]!=[r["id"] for r in prior]:
                raise ValueError("Baseline inventory mismatch")
            for row,previous in zip(rows,prior,strict=True):
                if row["heads"]!=previous["gold_heads"] or row["labels"]!=previous["gold_labels"]:
                    raise ValueError("Baseline gold mismatch")
            metrics[name],observations[name]=report(rows,learned,prior,withheld)
            print(name,{k:{m:round(v,4) if isinstance(v,float) else v for m,v in d.items() if m in ("precision","recall","f1","new_correct","new_wrong","lost_correct","unseen_recall")} for k,d in metrics[name].items()},flush=True)
    # This is a development experiment only. A false new role is not licensed
    # by an aggregate F1 gain. No trained grammar is installed in the runtime.
    eligible=all(m["additive"]["new_wrong"]==0 and m["additive"]["lost_correct"]==0 for m in metrics.values()) and any(m["additive"]["new_correct"]>0 for m in metrics.values())
    result=dict(development_only=True,promotion_eligible=False,official_test_read=False,
        source_sha256=sha(Path(__file__).read_bytes()),inventory_sha256=MANIFEST_SHA,
        previous_frozen_sha256=FROZEN51_SHA,previous_observations_sha256=sha(old_path.read_bytes()),
        prior_round52_sha256=ROUND52_SHA,configuration=dict(radii=RADII,min_template_support=MIN_TEMPLATE_SUPPORT,min_suffix_types=MIN_SUFFIX_TYPES),
        deterministic=True,artifacts=artifacts,metrics=metrics,observations=observations,
        development_retention_candidate=eligible,
        limitations=["Gold tokenization supplied, not raw documents.",
          "UD syntactic edges are not semantic entailment or causal/temporal truth.",
          "Unanimity on training occurrences does not certify generalization."])
    path=output/"results.json"
    with path.open("x",encoding="utf-8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
    print("results",eligible,sha(path.read_bytes()),flush=True)

if __name__=="__main__":
    main()
