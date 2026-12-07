#!/usr/bin/env python3
"""C97 CPU-only class-disjoint lexical-anchor ranking experiment.

Fit vectorizers and anchor representations on train intents only. Select a
single ranking configuration and safe acceptance policy on calibration intents
across both domains. Evaluate once on the registered exposed validation views.
No model mutation, no label strings as input, no production admission.
"""
from __future__ import annotations

import argparse
import hashlib
import itertools
import json
import re
from collections import Counter
from pathlib import Path

import numpy as np
from scipy import sparse
from sklearn.feature_extraction.text import TfidfVectorizer
from sklearn.preprocessing import normalize

from v9_9_3_build_evidence import ROOT, sha, source_snapshot

DOMAINS = ("banking77", "clinc150")
GRID = tuple(itertools.product((0., .25, .5, .75, 1.), (0., .25, .5, .75, 1.)))
FAR_LIMIT, ACC_LIMIT = .08, .90
FROZEN = "5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"
SEEDS = (101, 102, 103, 104, 105)


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def read(path):
    return json.loads(path.read_text(encoding="utf8"))


def jsonl(path):
    return [json.loads(x) for x in path.read_text(encoding="utf8").splitlines() if x.strip()]


def key(text):
    return " ".join(re.findall(r"\w+", text.casefold()))


def partition(root, domain, split, registry):
    labels = registry[{"train": "train_intents", "calibration": "calibration_intents",
                       "validation": "unseen_eval_intents"}[split]]
    excluded = set(registry.get({"train": "excluded_train_ids", "calibration": "excluded_cal_ids",
                                 "validation": "excluded_val_ids"}[split], []))
    rows = jsonl(root / f"data/datasets/dev_export/{domain}/{split}.jsonl")
    selected = [r for r in rows if r["id"] not in excluded and
                (r["label"] in labels and not r["is_oos"] or
                 split != "train" and r["is_oos"])]
    require(len(set(labels)) == len(labels) and len({r["id"] for r in selected}) == len(selected),
            "duplicate registered labels or rows")
    require(all(any(r["label"] == label for r in selected) for label in labels), "empty class")
    return labels, selected


def fit_anchors(train, desc):
    texts = [r["text"] for _, rows in train.values() for r in rows]
    classes = [(d, label) for d, (labels, _) in train.items() for label in labels]
    dtexts = [desc[d][label][field] for d, label in classes for field in ("primary", "paraphrase")]
    vectorizers = (
        TfidfVectorizer(analyzer="word", ngram_range=(1, 2), sublinear_tf=True, min_df=2,
                        token_pattern=r"(?u)\b\w+\b", dtype=np.float64),
        TfidfVectorizer(analyzer="char_wb", ngram_range=(3, 5), sublinear_tf=True, min_df=2,
                        dtype=np.float64),
    )
    result = []
    for vec in vectorizers:
        vec.fit(texts + dtexts)
        qcenters, dcenters = [], []
        for d, label in classes:
            qs = [r["text"] for r in train[d][1] if r["label"] == label]
            q = vec.transform(qs).mean(axis=0)
            c = vec.transform([desc[d][label]["primary"], desc[d][label]["paraphrase"]]).mean(axis=0)
            qcenters.append(sparse.csr_matrix(q))
            dcenters.append(sparse.csr_matrix(c))
        result.append((vec, normalize(sparse.vstack(qcenters)), normalize(sparse.vstack(dcenters))))
    return result


def scores(model, texts, candidates):
    direct, anchors = [], []
    for vec, qcenters, dcenters in model:
        q, c = vec.transform(texts), vec.transform(candidates)
        direct.append((q @ c.T).toarray())
        # Coordinates refer to paired training-class anchors, never to new label IDs.
        q_a = normalize((q @ qcenters.T).toarray())
        c_a = normalize((c @ dcenters.T).toarray())
        anchors.append(q_a @ c_a.T)
    return np.stack(direct + anchors, axis=-1)


def blend(tensor, policy):
    char, anchor = policy
    return (1-anchor) * ((1-char)*tensor[...,0] + char*tensor[...,1]) + anchor * (
        (1-char)*tensor[...,2] + char*tensor[...,3])


def episodes(model, labels, rows, descriptions, phase, domain, field="primary"):
    candidates = [descriptions[l][field] for l in labels]
    present = [r for r in rows if not r["is_oos"]]
    natural = [r for r in rows if r["is_oos"]]
    arr = scores(model, [r["text"] for r in present+natural], candidates)
    out = []
    for i, row in enumerate(present):
        gold = labels.index(row["label"])
        out.append((row, "present", labels, gold, arr[i]))
        # Banking calibration and both evaluation sets use registered dropped pools.
        # Also include dropped CLINC calibration examples so presence is calibrated
        # on both natural and candidate-removed negatives, separately.
        if i % 3 == 0:
            idx = [j for j in range(len(labels)) if j != gold]
            out.append((row, "missing", [labels[j] for j in idx], -1, arr[i,idx]))
    if domain == "clinc150":
        for i, row in enumerate(natural, len(present)):
            out.append((row, "natural", labels, -1, arr[i]))
    return out


def ranked(episodes, weights):
    result = []
    for row, kind, labels, gold, features in episodes:
        values = blend(features, weights)
        order = sorted(range(len(labels)), key=lambda j: (-float(values[j]), labels[j]))
        best, runner = order[:2]
        result.append(dict(id=row["id"], text_sha256=hashlib.sha256(row["text"].encode()).hexdigest(),
                           kind=kind, gold=labels[gold] if gold >= 0 else None,
                           top1=labels[best], correct=gold == best, score=float(values[best]),
                           margin=float(values[best]-values[runner]), ranking=[labels[j] for j in order]))
    return result


def metrics(rows, cutoff):
    p = [r for r in rows if r["kind"] == "present"]
    def accepted(r):
        return cutoff is not None and r["score"] >= cutoff[0] and r["margin"] >= cutoff[1]
    a = [r for r in p if accepted(r)]
    correct = sum(r["correct"] for r in a)
    neg = {}
    for kind in ("missing", "natural"):
        n = [r for r in rows if r["kind"] == kind]
        if n:
            neg[kind] = dict(total=len(n), false_accepts=sum(accepted(r) for r in n),
                             far=sum(accepted(r) for r in n)/len(n))
    return dict(present=len(p), top1=sum(r["correct"] for r in p)/len(p),
                accepted=len(a), correct_resolution=correct/len(p),
                selective_accuracy=correct/len(a) if a else None, negatives=neg)


def select(cal):
    # A common ranking config across domains: maximize worst-domain accuracy
    # rather than optimizing only the easy domain. All choices use calibration.
    candidates = []
    for weights in GRID:
        rows = {name: ranked(eps, weights) for name, eps in cal.items()}
        top = [metrics(r, None)["top1"] for r in rows.values()]
        candidates.append((min(top), sum(top)/len(top), weights, rows))
    worst, mean, weights, rows = max(candidates, key=lambda x: (x[0], x[1], -x[2][1], -x[2][0]))
    # A common fixed threshold pair, tested against every domain and negative type.
    # Candidate values are fixed a priori; avoid optimizing on evaluation.
    policies = []
    for cutoff in itertools.product(np.linspace(0, 1, 41), np.linspace(0, .4, 21)):
        results = {d: metrics(r, cutoff) for d, r in rows.items()}
        if all(m["accepted"] >= 10 and m["selective_accuracy"] >= ACC_LIMIT and
               all(n["far"] <= FAR_LIMIT for n in m["negatives"].values()) for m in results.values()):
            cr = [m["correct_resolution"] for m in results.values()]
            policies.append((min(cr), sum(cr)/len(cr), tuple(map(float,cutoff))))
    cutoff = max(policies)[2] if policies else None
    return dict(weights=list(weights), cutoff=list(cutoff) if cutoff else None,
                calibration_min_top1=worst, calibration_mean_top1=mean,
                feasible_policies=len(policies),
                calibration={d: metrics(r, cutoff) for d, r in rows.items()})


def check_partition(train, cal, val):
    for d in DOMAINS:
        sets = [set(x[d][0]) for x in (train, cal, val)]
        require(not any(a&b for a,b in itertools.combinations(sets,2)), "class leakage")
    # Exact normalized query collisions across different domains and splits
    # are excluded from fitting rather than silently treating as independent.
    hold = {key(r["text"]) for p in (cal, val) for _, rows in p.values() for r in rows}
    removed = 0
    for d, (labels, rows) in train.items():
        kept = [r for r in rows if key(r["text"]) not in hold]
        removed += len(rows)-len(kept)
        require(all(any(r["label"] == l for r in kept) for l in labels), "empty train class after decontamination")
        train[d] = (labels, kept)
    return removed


def fixed_fusion(rows, seed_record, domain):
    # Equal reciprocal-rank fusion is fixed in advance; no validation tuning.
    # Only the full present pools are compared; ALR gives top-10, not full ranks.
    model_rows = seed_record[domain]["cases"]["id"]
    p = [r for r in rows if r["kind"] == "present"]
    require(len(p) == len(model_rows), "fusion inventory length mismatch")
    hits, base_hits, rescue, regress = 0,0,0,0
    for row, base in zip(p, model_rows):
        require(row["text_sha256"] == base["query_sha256"] and row["gold"] == base["gold"],
                "fusion query/gold mismatch")
        ranks = [r["label"] for r in base["ranking_top_10"]]
        require(bool(ranks) and len(ranks)==len(set(ranks)) and set(ranks)<=set(row["ranking"]),
                "invalid ALR rank inventory")
        vals = {label:1/(10+i+1) for i,label in enumerate(row["ranking"])}
        for i,label in enumerate(ranks):
            vals[label] += 1/(10+i+1)
        winner = min(vals, key=lambda label:(-vals[label],label))
        before, after = ranks[0]==row["gold"], winner==row["gold"]
        hits += after; base_hits += before; rescue += after and not before; regress += before and not after
    return dict(total=len(p), baseline_top1=base_hits/len(p), fused_top1=hits/len(p),
                rescued=rescue, regressed=regress)


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--seed-dir", type=Path, required=True)
    args = ap.parse_args()
    require(not args.out.exists(), "output exists")
    data = Path("data")
    split_path = data/"eval/v9/natural_splits.json"
    registry = read(ROOT/split_path)
    paths = [split_path]+[data/f"eval/v9/{d}_descriptions.json" for d in DOMAINS]+[
        data/f"datasets/dev_export/{d}/{s}.jsonl" for d in DOMAINS for s in ("train","calibration","validation")]
    input_pins = {p.as_posix():sha(ROOT/p) for p in paths}
    snapshot = source_snapshot()
    desc = {d:read(ROOT/data/f"eval/v9/{d}_descriptions.json") for d in DOMAINS}
    train, cal, val = [{d:partition(ROOT,d,s,registry[d]) for d in DOMAINS}
                       for s in ("train","calibration","validation")]
    removed = check_partition(train,cal,val)
    model = fit_anchors(train,desc)
    cal_ep = {d:episodes(model,*cal[d],desc[d],"cal",d) for d in DOMAINS}
    policy = select(cal_ep)
    # Freeze selection before ranking exposed validation data.
    policy_sha = hashlib.sha256(json.dumps(policy,sort_keys=True,allow_nan=False).encode()).hexdigest()
    eval_rows = {d:ranked(episodes(model,*val[d],desc[d],"eval",d),policy["weights"]) for d in DOMAINS}
    evaluation = {d:metrics(rows,policy["cutoff"]) for d,rows in eval_rows.items()}
    paraphrase = {d:metrics(ranked(episodes(model,*val[d],desc[d],"eval",d,"paraphrase"),policy["weights"]),
                           policy["cutoff"]) for d in DOMAINS}
    fusion, captures = {}, {}
    for seed in SEEDS:
        path = args.seed_dir/f"seed{seed}-eval.json"
        a = read(path); captures[str(seed)] = sha(path)
        p = a["provenance"]
        require(p["source_snapshot"]==snapshot and p["cache_enabled"] is False
                and p["probe_only"] is False and a["capture"]["exit_code"]==0,
                "stale ALR seed capture")
        from v9_9_3_build_evidence import payload_digest
        require(payload_digest({k:v for k,v in a.items() if k!="capture"})==a["capture"]["raw_payload_sha256"],
                "mutated ALR capture")
        if seed==104:
            require(p["model_sha256"]==FROZEN,"frozen model changed")
        fusion[str(seed)] = {d:fixed_fusion(eval_rows[d],a,d) for d in DOMAINS}
    require(all(sha(ROOT/p)==h for p,h in input_pins.items()) and source_snapshot()==snapshot,
            "experiment inputs changed")
    report = dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                  source_snapshot_sha256=snapshot,base_sha256=FROZEN,script_sha256=sha(Path(__file__)),
                  inputs=input_pins,seed_capture_sha256=captures,train_overlap_removed=removed,
                  training_classes={d:len(train[d][0]) for d in DOMAINS},
                  training_rows={d:len(train[d][1]) for d in DOMAINS},
                  policy=policy,policy_sha256=policy_sha,evaluation=evaluation,
                  paraphrase_evaluation=paraphrase,fixed_rrf_rank_only=fusion,
                  limitations=["CPU Python prototype, no deployed Rust change.",
                               "Class-disjoint train/calibration/validation; exact text overlap excluded from fit using input hashes, not evaluation labels.",
                               "RRF is a fixed rank-only diagnostic on captured top-10, not an approved acceptance policy.",
                               "Exposed development evaluation, not independent protected qualification."])
    with args.out.open("x",encoding="utf8") as f:json.dump(report,f,indent=2,allow_nan=False);f.write("\n")
    print(json.dumps({k:report[k] for k in ("policy","evaluation","paraphrase_evaluation","fixed_rrf_rank_only")},indent=1),flush=True)


if __name__=="__main__":
    main()
