#!/usr/bin/env python3
"""Round 46: development-only evidence-set coverage and relation research.

Use existing frozen train/dev captures only. Recover alternative rationale sets
from original annotations; incomplete annotation coverage is not a neutral or
contradicting semantic label. No exposed external rows or sealed data are read.
"""
from __future__ import annotations

import itertools
import hashlib
import json
import tarfile
from pathlib import Path

import numpy as np
import torch
from torch import nn
from torch.nn import functional as F

from v9_9_3_relation_round43 import ROOT, SEEDS, checked, json_bytes, read_jsonl, sha

ROUND45 = ROOT / "target/round45"
OUT = ROOT / "target/round46/evidence-set"
MANIFEST = "5cc73f54b668813365e65538f5b86372613252340df21d77d764526f63e6e113"
CAPTURE_MANIFEST = ROUND45 / "document-training/frozen-heads.json"
MAX_SHORTLIST = 12
MAX_SET = 3
torch.set_num_threads(4)

def read_member(archive, name):
    member = archive.getmember("data/" + name)
    if not member.isfile() or member.size > 100_000_000:
        raise ValueError("Invalid archive member")
    with archive.extractfile(member) as stream:
        return [json.loads(line) for line in stream if line.strip()]


def rationale_sets(rows, archive):
    """Keep disjunctive alternatives and conjunctive sentences distinct."""
    with tarfile.open(archive, "r:gz") as source:
        corpus = {str(r["doc_id"]): r for r in read_member(source, "corpus.jsonl")}
        claims = {str(r["id"]): r for r in read_member(source, "claims_train.jsonl")}
    result = {}
    for row in rows:
        if row["id"].startswith("faquad:"):
            result[row["id"]] = [[span] for span in row["spans"]]
            continue
        _, claim_id, doc_id = row["id"].split(":")
        sentences = corpus[doc_id]["abstract"]
        doc = " ".join(sentences)
        if doc != row["document"] or claims[claim_id]["claim"] != row["claim"]:
            raise ValueError("Annotation identity mismatch")
        offsets, pos = [], 0
        for sentence in sentences:
            offsets.append([len(doc[:pos].encode()), len(doc[:pos+len(sentence)].encode())])
            pos += len(sentence) + 1
        alternatives = claims[claim_id]["evidence"][doc_id]
        if any(a["label"] != row["relation"] for a in alternatives):
            raise ValueError("Relation identity mismatch")
        sets = [[offsets[i] for i in a["sentences"]] for a in alternatives]
        if not sets or not all(sets):
            raise ValueError("Empty rationale")
        if {tuple(s) for group in sets for s in group} != {tuple(s) for s in row["spans"]}:
            raise ValueError("Rationale union mismatch")
        result[row["id"]] = sets
    return result


def merge_ranges(ranges):
    merged = []
    for start, end in sorted(ranges):
        if not 0 <= start < end:
            raise ValueError("Invalid source range")
        if merged and merged[-1][1] >= start:
            merged[-1][1] = max(end, merged[-1][1])
        else:
            merged.append([start, end])
    return merged


def complete_set(ranges, alternatives):
    merged = merge_ranges(ranges)
    return any(all(any(a <= start and end <= b for a, b in merged)
                   for start, end in rationale) for rationale in alternatives)


def features(windows, indices, length):
    selected = [windows[i] for i in indices]
    x = np.asarray([w["base"] + w["relation"] for w in selected], dtype=np.float32)
    ranges = [(w["start"], w["end"]) for w in selected]
    union = sum(b-a for a,b in merge_ranges(ranges))
    raw = sum(b-a for a,b in ranges)
    # Pool relation and retrieval features jointly; preserve contrary evidence
    # via both extrema. Source coverage/overlap discourages duplicate windows.
    return np.concatenate((x.min(0), x.max(0), x.mean(0),
                           [len(indices)/MAX_SET, union/length, union/raw,
                            (max(b for _,b in ranges)-min(a for a,_ in ranges))/length]))


def make_examples(rows, observations, alternatives):
    result = []
    if len(rows) != len(observations):
        raise ValueError("Capture size mismatch")
    for row, obs in zip(rows, observations, strict=True):
        if row["id"] != obs["id"]:
            raise ValueError("Capture row mismatch")
        windows = obs["windows"]
        length = len(row["document"].encode())
        if any(not 0 <= w["start"] < w["end"] <= length for w in windows):
            raise ValueError("Window outside source")
        if not windows:
            continue
        ranking = sorted(range(len(windows)), key=lambda i: (
            -0.5*(windows[i]["base"][0]+windows[i]["base"][2]), i))
        pool = sorted(ranking[:MAX_SHORTLIST])
        # Compare the same fixed evidence budget. Include smaller sets so the
        # selector may return a minimal annotated rationale.
        candidates = [s for k in range(1, min(MAX_SET, len(pool))+1)
                      for s in itertools.combinations(pool, k)]
        baseline = tuple(sorted(ranking[:MAX_SET]))
        labels = [complete_set([(windows[i]["start"], windows[i]["end"]) for i in s],
                               alternatives[row["id"]]) for s in candidates]
        relation = {"SUPPORT": 0, "CONTRADICT": 1}.get(row.get("relation"), -1)
        if "relation" in row and relation < 0:
            raise ValueError("Unrecognized scientific relation")
        raw = np.stack([features(windows,s,length) for s in candidates]).astype(np.float32)
        if not np.isfinite(raw).all():
            raise ValueError("Non-finite feature")
        result.append(dict(id=row["id"], language=row["language"],
                           complete=obs["complete"] and not obs["claim_truncated"],
                           features=torch.from_numpy(raw), gold=torch.tensor(labels),
                           candidates=candidates, baseline=candidates.index(baseline),
                           native_relation=int(windows[ranking[0]]["relation"][2] >
                                               windows[ranking[0]]["relation"][0]),
                           native_relation_probs=windows[ranking[0]]["relation"],
                           relation=relation, windows=len(windows)))
    return result


class SetHead(nn.Module):
    def __init__(self, dim):
        super().__init__()
        self.encoder = nn.Sequential(nn.Linear(dim, 48), nn.GELU(),
                                     nn.Linear(48, 24), nn.GELU())
        self.coverage = nn.Linear(24, 1)
        self.relation = nn.Linear(24, 2)

    def forward(self, features):
        h = self.encoder(features)
        return self.coverage(h).squeeze(-1), self.relation(h)


def fit(rows, seed):
    torch.manual_seed(seed)
    rng = np.random.default_rng(seed)
    eligible = [r for r in rows if r["complete"] and r["gold"].any()]
    if not eligible:
        raise ValueError("No complete annotated training sets")
    model = SetHead(eligible[0]["features"].shape[1])
    opt = torch.optim.AdamW(model.parameters(), lr=.002, weight_decay=.02)
    for _ in range(350):
        examples = [eligible[i] for i in rng.choice(len(eligible), 16, replace=True)]
        losses = []
        for r in examples:
            score, relation = model(r["features"])
            gold = r["gold"]
            # Per-document balanced loss prevents long documents dominating.
            loss = F.softplus(-score[gold]).mean()
            if (~gold).any():
                loss = loss + F.softplus(score[~gold]).mean()
            # Annotation completeness and truth are different objectives.
            # No semantic label is assigned to incomplete sets.
            if r["relation"] >= 0:
                target = torch.full((int(gold.sum()),), r["relation"], dtype=torch.long)
                loss = loss + F.cross_entropy(relation[gold], target)
            # Retain a native complete set during training.
            if gold[r["baseline"]] and (~gold).any():
                loss = loss + F.relu(.2 - score[r["baseline"]] + score[~gold].max())
            losses.append(loss)
        opt.zero_grad()
        torch.stack(losses).mean().backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 1.)
        opt.step()
    return model


@torch.no_grad()
def evaluate(rows, model=None):
    observations = []
    for r in rows:
        baseline = r["baseline"]
        if model is None:
            chosen = baseline
            # Preserve native neutral, rather than force a binary answer.
            winner = int(np.argmax(r["native_relation_probs"]))
            predicted = {0: 0, 1: -1, 2: 1}[winner]
        else:
            score, relation = model(r["features"])
            chosen = int(score.argmax())
            predicted = int(relation[chosen].argmax()) if score[chosen] > 0 else -1
        covered = bool(r["gold"][chosen]) and r["complete"]
        observations.append(dict(id=r["id"], language=r["language"], selected=r["candidates"][chosen],
                                 baseline=r["candidates"][baseline], coverage=covered,
                                 oracle=bool(r["gold"].any()) and r["complete"],
                                 relation=predicted, gold_relation=r["relation"],
                                 joint_correct=covered and predicted == r["relation"] and r["relation"] >= 0,
                                 complete=r["complete"], windows=r["windows"]))
    return observations


def summarize(rows, baseline):
    if [r["id"] for r in rows] != [r["id"] for r in baseline]:
        raise ValueError("Evaluation row mismatch")
    return dict(n=len(rows), coverage=sum(r["coverage"] for r in rows),
                oracle=sum(r["oracle"] for r in rows),
                recovered=sum(r["coverage"] and not b["coverage"] for r,b in zip(rows,baseline)),
                regressed=sum(b["coverage"] and not r["coverage"] for r,b in zip(rows,baseline)),
                relation_n=sum(r["gold_relation"] >= 0 for r in rows),
                joint_correct=sum(r["joint_correct"] for r in rows),
                joint_regressed=sum(b["joint_correct"] and not r["joint_correct"] for r,b in zip(rows,baseline)),
                joint_recovered=sum(r["joint_correct"] and not b["joint_correct"] for r,b in zip(rows,baseline)))


def main():
    manifest = json.loads(checked(ROUND45/"document/manifest.json", MANIFEST).read_bytes())
    capture_manifest = json.loads(CAPTURE_MANIFEST.read_bytes())
    if capture_manifest["inventory_sha256"] != MANIFEST:
        raise ValueError("Capture manifest does not match inventory")
    archive = checked(ROUND45/"document/scifact.tar.gz", manifest["sources"]["scifact"]["sha256"])
    datasets, identities = {}, {}
    OUT.mkdir(parents=True, exist_ok=False)
    for split in ("train", "dev"):
        inv = checked(ROUND45/f"document/{split}.jsonl", manifest["artifacts"][split]["sha256"])
        cap = checked(ROUND45/f"document-training/{split}-capture.jsonl", capture_manifest["captures"][split]["sha256"])
        rows, observations = read_jsonl(inv), read_jsonl(cap)
        alt = rationale_sets(rows, archive)
        datasets[split] = make_examples(rows, observations, alt)
        identities[split] = dict(inventory_sha256=sha(inv), capture_sha256=sha(cap),
                                 rationale_sha256=hashlib.sha256(json_bytes(alt)).hexdigest())
    base = evaluate(datasets["dev"])
    all_rows = {"native": base}
    metrics = {"native": summarize(base,base)}
    print("native", metrics["native"], flush=True)
    heads = {}
    for seed in SEEDS:
        model = fit(datasets["train"], seed)
        name = str(seed)
        predictions = evaluate(datasets["dev"], model)
        all_rows[name] = predictions
        metrics[name] = summarize(predictions,base)
        path = OUT/f"head-{seed}.json"
        path.write_bytes(json_bytes({k:v.tolist() for k,v in model.state_dict().items()})+b"\n")
        heads[name] = sha(path)
        print(name,metrics[name],flush=True)
    report = dict(development_only=True, promotion_eligible=False,
                  source_sha256=sha(Path(__file__)), document_manifest_sha256=MANIFEST,
                  capture_manifest_sha256=sha(CAPTURE_MANIFEST),
                  model_sha256=capture_manifest["model_sha256"],
                  extractor_sha256=capture_manifest["extractor_sha256"],
                  archive_sha256=sha(archive), identities=identities,
                  heads=heads, metrics=metrics, observations=all_rows,
                  limitations=["Previously exposed development set; no independent qualification.",
                               "Complete annotation coverage is a retrieval proxy, not semantic necessity or sufficiency.",
                               "Binary scientific relation head is diagnostic; neutral is not supervised.",
                               "No runtime integration or policy changes."])
    (OUT/"results.json").write_bytes(json_bytes(report)+b"\n")
    print("results",sha(OUT/"results.json"),flush=True)


if __name__ == "__main__":
    main()
