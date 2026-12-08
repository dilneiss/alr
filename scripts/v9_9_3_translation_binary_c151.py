"""C151: deterministic lossless binary transport for C150 translation weights.

Research only. Preserve exact f64 probabilities, validate the complete binary
inventory and replay the already exposed C133 development rankings.
"""
from __future__ import annotations

import argparse
import hashlib
import math
import struct
from pathlib import Path

import numpy as np
from sklearn.feature_extraction.text import TfidfVectorizer

from v9_9_3_translation_c150 import Translation, tokens, evaluate, BACKGROUND, STEPS
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins
from v9_9_3_inner_split_c133 import ROOT, PINS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_build_evidence import source_snapshot

MAGIC = b"ALRLT001"
MAX_BYTES = 32 * 1024 * 1024
MAX_WORDS = 100_000
MAX_EDGES = 1_000_000
CAPTURE_SHA = "f5bc33b034032780115096c0318c7d1870e2cdee63c8e24c6869945c397edd78"
LOCK_SHA = "07e8328f3c942debf3d62bfb5d97c8071f650ea2cd61c26048a75031220c5de3"
VERDICT_SHA = "85ccac673b10d08eecc00f7b64cf53aff03094a68ce5aafdde438e162b509b32"


def probability(value):
    require(type(value) in (float,int) and math.isfinite(value) and 0 < value <= 1, "invalid probability")
    return float(value)


def word_bytes(word):
    require(isinstance(word,str) and tokens(word)==[word], "invalid token")
    value=word.encode("utf8")
    require(0<len(value)<=4096,"invalid token length")
    return struct.pack("<H",len(value))+value


def pack(artifact):
    require(set(artifact)=={"background","table","steps","background_mix"} and artifact["steps"]==STEPS and artifact["background_mix"]==BACKGROUND,"unexpected model schema")
    bg,table=artifact["background"],artifact["table"]
    words=sorted(bg); desc=sorted(table)
    require(0<len(words)<=MAX_WORDS and 0<len(desc)<=MAX_WORDS,"invalid vocabulary size")
    index={w:i for i,w in enumerate(words)}
    edges=sum(len(row) for row in table.values())
    require(0<edges<=MAX_EDGES,"invalid edge inventory")
    body=bytearray(MAGIC+struct.pack("<IIId",len(words),len(desc),edges,BACKGROUND))
    require(abs(math.fsum(map(probability,bg.values()))-1)<1e-9,"background normalization")
    for w in words:
        body.extend(word_bytes(w));body.extend(struct.pack("<d",probability(bg[w])))
    for d in desc:
        row=table[d]
        require(bool(row) and set(row)<=index.keys() and abs(math.fsum(map(probability,row.values()))-1)<1e-9,"invalid channel")
        body.extend(word_bytes(d));body.extend(struct.pack("<I",len(row)))
        for w in sorted(row,key=index.__getitem__):
            body.extend(struct.pack("<Id",index[w],probability(row[w])))
    require(len(body)+32<=MAX_BYTES,"artifact size limit")
    return bytes(body)+hashlib.sha256(body).digest()


def unpack(data):
    require(60<=len(data)<=MAX_BYTES,"invalid binary length")
    body=data[:-32]
    require(hashlib.sha256(body).digest()==data[-32:],"checksum mismatch")
    pos=0
    def take(n):
        nonlocal pos
        require(0<=n<=len(body)-pos,"truncated artifact")
        value=body[pos:pos+n];pos+=n
        return value
    def get(fmt):
        return struct.unpack(fmt,take(struct.calcsize(fmt)))
    def word():
        n,=get("<H")
        require(0<n<=4096,"invalid token length")
        w=take(n).decode("utf8")
        require(tokens(w)==[w],"invalid token")
        return w
    require(take(8)==MAGIC,"invalid magic")
    nq,nd,ne,mix=get("<IIId")
    require(0<nq<=MAX_WORDS and 0<nd<=MAX_WORDS and 0<ne<=MAX_EDGES and mix==BACKGROUND,"invalid header")
    words=[];bg={}
    for _ in range(nq):
        w=word();v,=get("<d")
        require(not words or w>words[-1],"unordered or duplicate token")
        words.append(w);bg[w]=probability(v)
    table={};last=None;seen=0
    for _ in range(nd):
        d=word();n,=get("<I")
        require((last is None or d>last) and 0<n<=min(nq,ne-seen),"invalid channel header")
        last=d;row={};prior=-1
        for _ in range(n):
            i,v=get("<Id")
            require(prior<i<nq,"invalid or duplicate edge")
            row[words[i]]=probability(v);prior=i
        table[d]=row;seen+=n
    require(pos==len(body) and seen==ne,"trailing data or edge count mismatch")
    artifact=dict(background=bg,table=table,steps=STEPS,background_mix=mix)
    require(pack(artifact)==data,"noncanonical artifact")
    return artifact


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--split",type=Path,required=True)
    p.add_argument("--work",type=Path,required=True)
    p.add_argument("--out-dir",type=Path,required=True)
    a=p.parse_args()
    require(not a.out_dir.exists(),"output exists")
    capture_path=ROOT/"data/audit/v9/v9.9.3/translation-c150.json"
    verdict=ROOT/"target/c147-staged-verification.json"
    lock_path=a.work/"selection-lock.json"
    require(sha(capture_path)==CAPTURE_SHA and sha(lock_path)==LOCK_SHA and sha(verdict)==VERDICT_SHA,"historical identity drift")
    capture,lock=read(capture_path),read(lock_path)
    snapshot=source_snapshot()
    require(capture["source_snapshot"]==snapshot and read(verdict)["summary"]["engineering_ok"] is True,"unexpected source or engineering state")
    pins={capture_path:CAPTURE_SHA,lock_path:LOCK_SHA,verdict:VERDICT_SHA,a.work/"protocol.json":lock["protocol_sha256"],a.work/"translation.json":lock["translation_sha256"],a.work/"lexical.json":lock["lexical_sha256"],**{ROOT/r:h for r,h in PINS.items()}}
    verify_pins(pins)
    data,_=canonical_inventory()
    canonical=canonical_role_digests(data)
    del data
    manifest_path=a.split/"manifest.json"
    manifest=read(manifest_path)
    require(manifest["canonical_role_sha256"]==canonical and manifest["inputs"]==PINS,"noncanonical split")
    pins[manifest_path]=sha(manifest_path)
    selection_path=a.split/"inner-selection.json"
    pins[selection_path]=manifest["files"][selection_path.name]
    verify_pins(pins)
    artifact=read(a.work/"translation.json")
    binary=pack(artifact)
    decoded=unpack(binary)
    require(decoded==artifact,"lossless transport mismatch")
    model=Translation();model.background=decoded["background"];model.table=decoded["table"]
    lex=read(a.work/"lexical.json")
    lexical=TfidfVectorizer(tokenizer=tokens,token_pattern=None,lowercase=False,ngram_range=(1,2),sublinear_tf=True,vocabulary=lex["vocabulary"])
    lexical.idf_=np.asarray(lex["idf"],dtype=np.float64)
    selection=verify_role_document(read(selection_path),"inner-selection",canonical)
    metrics,observations=evaluate(model,lexical,selection)
    require(metrics==capture["metrics"] and observations==capture["observations"],"ranking parity failed")
    require(source_snapshot()==snapshot,"source drift")
    verify_pins(pins)
    a.out_dir.mkdir(parents=True,exist_ok=False)
    path=a.out_dir/"translation.alrlt"
    with path.open("xb") as f:f.write(binary)
    require(sha(path)==hashlib.sha256(binary).hexdigest(),"binary write mismatch")
    original=(a.work/"translation.json").stat().st_size
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=snapshot,inputs={str(k):v for k,v in pins.items()},
                binary_sha256=sha(path),format="ALRLT001 little-endian float64",
                vocabulary=len(decoded["background"]),channels=len(decoded["table"]),edges=sum(map(len,decoded["table"].values())),
                original_json_bytes=original,binary_bytes=len(binary),reduction=1-len(binary)/original,
                rankings=sum(len(r) for r in observations.values()),ranking_fields_compared=3,
                changed_rankings=0,exact_weight_roundtrip=True,metrics=metrics,
                limitations=["Translation component only; TF-IDF still uses original JSON.","Python replay on exposed development split; no Rust, latency, RSS or formal gate credit."])
    write(a.out_dir/"report.json",report)
    print({k:report[k] for k in ("vocabulary","channels","edges","original_json_bytes","binary_bytes","reduction","rankings","changed_rankings")},flush=True)


if __name__=="__main__":
    main()
