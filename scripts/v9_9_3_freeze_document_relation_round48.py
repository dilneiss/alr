#!/usr/bin/env python3
"""Freeze document- and hypothesis-disjoint ContractNLI development research.

Source: Koreeda & Manning (2021), CC BY 4.0,
https://stanfordnlp.github.io/contract-nli/
Only official train/dev JSON members are read. Official test remains untouched.
"""
from __future__ import annotations

import collections
import hashlib
import json
import re
import zipfile
from pathlib import Path

from v9_9_3_relation_round43 import ROOT, checked, json_bytes, sha

OUT = ROOT / "target/round48/contractnli"
SOURCE = "https://stanfordnlp.github.io/contract-nli/resources/contract-nli.zip"
SOURCE_SHA = "e03fc77bbf8b53e2976a250e81d8a294bc3d5e5fb014521e477dee9340d6287b"
LABELS = ("Entailment", "NotMentioned", "Contradiction")
LIMITS = {"train": 600, "dev": 120, "external": 120}


def digest(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def normalized(text):
    return " ".join(re.findall(r"\w+", text.casefold()))


def shingle(text):
    tokens = normalized(text).split()
    return {digest(" ".join(tokens[i:i+5]))[:16] for i in range(len(tokens)-4)}


def near(a, b):
    return bool(a and b) and len(a & b) / len(a | b) >= .85


def group_documents(train, external):
    # Hold out official dev documents first. No exact or high-overlap
    # normalized 5-gram document reuse across partitions.
    ext = sorted(external, key=lambda x: digest(str(x["id"])))
    dev = []
    fit = []
    outside = [shingle(d["text"]) for d in ext]
    train = sorted(train, key=lambda x: digest(str(x["id"])))
    withheld = [d for d in train if int(digest(str(d["id"]))[:8],16)%5==0]
    for d in withheld:
        s = shingle(d["text"])
        if not any(near(s, other) for other in outside):
            dev.append(d)
            outside.append(s)
    withheld_ids = {d["id"] for d in withheld}
    for d in train:
        if d["id"] not in withheld_ids:
            s = shingle(d["text"])
            if not any(near(s, other) for other in outside):
                fit.append(d)
    return {"train": fit, "dev": dev, "external": ext}


def row_for(doc, key, hypothesis):
    annotation = doc["annotation_sets"][0]["annotations"][key]
    label = annotation["choice"]
    assert label in LABELS
    # Preserve original text, offsets and source identity. Do not derive
    # NotMentioned from a missing retrieval span.
    doc_text = doc["text"]
    spans = []
    for idx in annotation["spans"]:
        lo, hi = doc["spans"][idx]
        if not 0 <= lo < hi <= len(doc_text):
            raise ValueError("Invalid gold span")
        spans.append([len(doc_text[:lo].encode()), len(doc_text[:hi].encode())])
    if bool(spans) != (label != "NotMentioned"):
        raise ValueError("Invalid label/span combination")
    return dict(id=f"contractnli:{doc['id']}:{key}", group=str(doc["id"]),
                hypothesis_id=key, language="en", claim=hypothesis,
                document=doc_text, spans=spans, relation=label)


def choose(rows, limit):
    by_label = collections.defaultdict(list)
    for row in rows:
        by_label[row["relation"]].append(row)
    chosen = []
    for label in LABELS:
        values = sorted(by_label[label], key=lambda r:digest(r["id"]))
        chosen += values[:limit//3]
    if len(chosen) < limit//2:
        raise ValueError("Insufficient label coverage")
    return sorted(chosen,key=lambda r:digest(r["id"]))


def main():
    archive = checked(OUT/"contract-nli.zip", SOURCE_SHA)
    with zipfile.ZipFile(archive) as z:
        sources = {}
        for split in ("train", "dev"):
            member = z.getinfo(f"contract-nli/{split}.json")
            if member.file_size > 100_000_000:
                raise ValueError("Unexpected dataset member size")
            sources[split] = json.loads(z.read(member))
    assert sources["train"]["labels"] == sources["dev"]["labels"]
    labels = {k:v["hypothesis"] for k,v in sources["train"]["labels"].items()}
    # Assign disjoint proposition families, including contradictions in each
    # group. Assignment precedes model extraction and any predictions.
    dev_keys = {"nda-7", "nda-16", "nda-11", "nda-13"}
    external_keys = {"nda-2", "nda-17", "nda-15", "nda-18"}
    groups = {"train": set(labels)-dev_keys-external_keys,
              "dev": dev_keys, "external": external_keys}
    docs = group_documents(sources["train"]["documents"], sources["dev"]["documents"])
    # Cross-partition text/claim exclusions against the earlier exposed
    # research inventories. Only train/dev artifacts are used for fitting.
    prior = set()
    for root in (ROOT/"target/round43", ROOT/"target/round44/external", ROOT/"target/round45/document"):
        for p in root.glob("*.jsonl"):
            with p.open(encoding="utf-8") as f:
                for line in f:
                    row = json.loads(line)
                    prior.update(digest(normalized(t)) for t in
                                 [row.get("claim",""), row.get("document",""), *row.get("records",[])] if t)
    artifacts = {}
    seen_docs = set()
    for split in ("external","dev","train"):
        rows = []
        for doc in docs[split]:
            doc_hash = digest(normalized(doc["text"]))
            if doc_hash in prior or doc_hash in seen_docs:
                continue
            for key in sorted(groups[split]):
                if digest(normalized(labels[key])) in prior:
                    continue
                rows.append(row_for(doc,key,labels[key]))
            seen_docs.add(doc_hash)
        selected = choose(rows,LIMITS[split])
        path = OUT/(split+".jsonl")
        with path.open("xb") as f:
            for row in selected:
                f.write(json_bytes(row)+b"\n")
        artifacts[split] = dict(sha256=sha(path), rows=len(selected),
            documents=len({r["group"] for r in selected}),
            labels=dict(collections.Counter(r["relation"] for r in selected)),
            hypotheses=sorted(groups[split]))
    manifest = dict(source=SOURCE, source_sha256=SOURCE_SHA, builder_sha256=sha(Path(__file__)),
        artifacts=artifacts, license="CC BY 4.0; Koreeda & Manning (2021)",
        frozen_before_predictions=True,
        limitations=["Balanced subsample, not official aggregate evaluation.",
          "Hypotheses and document groups are disjoint; 5-gram Jaccard >= .85 filtered across partitions.",
          "English legal domain only; historical backbone contamination not ruled out.",
          "Official test partition not read."])
    path=OUT/"manifest.json"
    with path.open("xb") as f:f.write(json_bytes(manifest)+b"\n")
    print(json.dumps(manifest,indent=2),flush=True)
    print("manifest",sha(path),flush=True)


if __name__=="__main__":
    main()
