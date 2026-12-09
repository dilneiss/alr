#!/usr/bin/env python3
"""Freeze human QA-SRL span graph supervision from train only.

Split by source document; all predicate surface forms in transfer groups are
held out of fitting. Question types are annotation-derived, not inferred
agent/patient identities. The original corpus is not exhaustively annotated.
"""
import collections,hashlib,json,re
from pathlib import Path
import pyarrow.parquet as pq
ROOT=Path(__file__).resolve().parents[1]
DIR=ROOT/"target/round63b/qasrl"
RAW=ROOT/"target/round63/qasrl/train.parquet"
SHA="ff019d3af9e0684a2f99653710f7b73eb005bb0dfabf18822c2f9bb5fdf4c18e"
def sha(b):return hashlib.sha256(b).hexdigest()
def key(s):return sha(s.encode())
def norm(s):return " ".join(s.casefold().split())
def document_id(g):
    if g.startswith("Wiki1k:"):
        parts=g.split(":")
        if len(parts)!=5 or parts[1] not in ("wikipedia","wikinews") or not all(p.isdigit() for p in parts[2:]):raise ValueError("unexpected Wiki1k ID: "+g)
        return ":".join(parts[:3])
    if g.startswith("TQA:") and re.fullmatch(r"TQA:T_\d+_\d+",g):return g.rsplit("_",1)[0]
    raise ValueError("unknown document ID: "+g)

def main():
    DIR.mkdir(parents=True,exist_ok=False)
    p=RAW
    assert sha(p.read_bytes())==SHA
    groups={};reject=collections.Counter()
    for batch in pq.ParquetFile(p).iter_batches(batch_size=4096):
        for r in batch.to_pylist():
            m=json.loads(r["metadata"]);g=m["group"];s=r["context"];ts=list(re.finditer(r"\S+",s))
            if not 3<=len(ts)<=64:reject["length"]+=1;continue
            i=m["predicate_index"]
            match=re.search(r" For predicate '.*?' at characters \[(\d+), (\d+)\)",r["question"])
            if not match or not 0<=i<len(ts) or (ts[i].start(),ts[i].end())!=tuple(map(int,match.groups())):
                reject["predicate"]+=1;continue
            starts={t.start():j for j,t in enumerate(ts)};ends={t.end():j+1 for j,t in enumerate(ts)}
            spans=[]
            for text,start in zip(r["answers"]["text"],r["answers"]["answer_start"],strict=True):
                end=start+len(text)
                if s[start:end]!=text or start not in starts or end not in ends:break
                spans.append((starts[start],ends[end]))
            else:
                q=r["question"].split(" For predicate ",1)[0]
                wh=q.split()[0].casefold() if q.split() else "other"
                wh=wh if wh in ("who","what","when","where","why","how") else "other"
                rec=groups.setdefault(g,dict(id=g,document=document_id(g),text=s,forms=[t.group() for t in ts],edges=[]))
                if rec["text"]!=s:raise ValueError("group mismatch")
                rec["edges"].extend([i,a,b,wh] for a,b in spans if a<b and b-a<=24 and not a<=i<b)
                continue
            reject["span"]+=1
    rows=[]
    for r in groups.values():
        r["edges"]=sorted(set(map(tuple,r["edges"])))
        if r["edges"]:rows.append(r)
    # Fixed bounded sample, before any fitting. Hold out predicate surface
    # types by hash, not a tuned list of verbs. Whole documents never cross.
    held={r["forms"][e[0]].casefold() for r in rows for e in r["edges"] if int(key("predicate:"+r["forms"][e[0]].casefold())[:8],16)%7==0}
    devdocs={r["document"] for r in rows if int(key("document:"+r["document"])[:8],16)%5==0}
    dev=[r for r in rows if r["document"] in devdocs]
    dev=sorted(dev,key=lambda r:key("dev:"+r["id"]))[:600]
    devtext={norm(r["text"]) for r in dev}
    train=[r for r in rows if r["document"] not in devdocs and norm(r["text"]) not in devtext and not any(r["forms"][e[0]].casefold() in held for e in r["edges"])]
    train=sorted(train,key=lambda r:key("train:"+r["id"]))[:7000]
    assert not {r["document"] for r in train}&{r["document"] for r in dev}
    assert not {norm(r["text"]) for r in train}&devtext
    manifest=dict(source_sha256=SHA,revision="cdef9250905c169a1bb8e2a2752dd906988352fa",source="https://huggingface.co/datasets/tasksource/qasrl-bank-spans",license="unspecified; local research only",official_validation_read=False,official_test_read=False,reject=dict(reject),heldout_surface_forms=sorted(held),partitions={})
    for name,rs in [("train",train),("dev",dev)]:
        path=DIR/(name+".jsonl")
        with path.open("xb") as f:
            for r in rs:f.write(json.dumps(r,ensure_ascii=False,sort_keys=True).encode()+b"\n")
        manifest["partitions"][name]=dict(rows=len(rs),documents=len({r["document"] for r in rs}),edges=sum(len(r["edges"]) for r in rs),heldout_edges=sum(r["forms"][e[0]].casefold() in held for r in rs for e in r["edges"]),sha256=sha(path.read_bytes()))
    path=DIR/"manifest.json"
    with path.open("x",encoding="utf8") as f:json.dump(manifest,f,ensure_ascii=False,sort_keys=True)
    print(manifest["partitions"],"manifest",sha(path.read_bytes()),flush=True)
if __name__=="__main__":main()
