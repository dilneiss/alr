#!/usr/bin/env python3
"""Prepare independent bilingual dependency-role research from UD v2.17.

The human annotated syntax is supervision for argument binding, not semantic
entailment. Official test files are not retrieved by this preparation.
"""
import hashlib
import json
import urllib.request
from pathlib import Path

ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/"target/round51/ud"
SOURCES={"en":("English-EWT","en_ewt"),"pt":("Portuguese-Bosque","pt_bosque")}
REVISION="r2.17"
ROLE_LABELS={"nsubj","nsubj:pass","csubj","csubj:pass","obj","iobj","obl:agent"}
MAX_TOKENS=64

def sha(data):
    return hashlib.sha256(data).hexdigest()

def fetch(language,split):
    repo,prefix=SOURCES[language]
    url=f"https://raw.githubusercontent.com/UniversalDependencies/UD_{repo}/{REVISION}/{prefix}-ud-{split}.conllu"
    path=OUT/f"{language}-{split}.conllu"
    with urllib.request.urlopen(url,timeout=60) as response:
        data=response.read(35_000_001)
    if len(data)>35_000_000 or not data.startswith(b"#"):
        raise ValueError("Unexpected source")
    with path.open("xb") as f:f.write(data)
    return data,dict(url=url,sha256=sha(data),bytes=len(data))

def read(data,language):
    for index,block in enumerate(data.decode("utf-8").strip().split("\n\n")):
        fields=[line.split("\t") for line in block.splitlines() if line and not line.startswith("#")]
        words=[f for f in fields if len(f)==10 and f[0].isdigit()]
        if not 2<=len(words)<=MAX_TOKENS:continue
        ids=[int(w[0]) for w in words]
        if ids!=list(range(1,len(words)+1)):continue
        if any(not w[6].isdigit() or int(w[6])>len(words) for w in words):continue
        forms=[w[1] for w in words]
        lemmas=[w[2].casefold() for w in words]
        heads=[int(w[6]) for w in words]
        labels=[w[7] for w in words]
        verbs=[lemmas[i] for i,w in enumerate(words) if w[3]=="VERB"]
        if not verbs:continue
        key=sha(" ".join(forms).casefold().encode())
        yield dict(id=f"{language}:{index}",language=language,forms=forms,
                   lemmas=lemmas,heads=heads,labels=labels,pos=[w[3] for w in words],
                   verb_lemmas=sorted(set(verbs)),text_sha256=key)

def write(path,rows):
    with path.open("xb") as f:
        for row in rows:f.write(json.dumps(row,ensure_ascii=False,sort_keys=True).encode()+b"\n")
    return dict(rows=len(rows),sha256=sha(path.read_bytes()),tokens=sum(len(r["forms"]) for r in rows))

def main():
    OUT.mkdir(parents=True,exist_ok=False)
    manifest=dict(revision=REVISION,license="CC BY-SA 4.0; UD English-EWT and Portuguese-Bosque contributors",
                  purpose="Syntactic role/head diagnostic, not semantic qualification",sources={},partitions={})
    for lang in SOURCES:
        train_data,train_meta=fetch(lang,"train")
        dev_data,dev_meta=fetch(lang,"dev")
        manifest["sources"][lang]={"train":train_meta,"dev":dev_meta}
        train,dev=list(read(train_data,lang)),list(read(dev_data,lang))
        # Withhold an entire deterministic predicate-lemma family sample.
        dev_verbs={v for r in dev for v in r["verb_lemmas"]}
        withheld={v for v in dev_verbs if int(sha((lang+":"+v).encode())[:8],16)%5==0}
        dev_keys={r["text_sha256"] for r in dev}
        train=[r for r in train if not set(r["verb_lemmas"])&withheld and r["text_sha256"] not in dev_keys]
        novel=[r for r in dev if set(r["verb_lemmas"])&withheld]
        seen=[r for r in dev if not set(r["verb_lemmas"])&withheld]
        if not train or not novel or not seen:raise ValueError("Empty split")
        assert not any(set(r["verb_lemmas"])&withheld for r in train)
        for name,rows in [("train",train),("dev_seen",seen),("dev_unseen",novel)]:
            manifest["partitions"][lang+"_"+name]=write(OUT/f"{lang}-{name}.jsonl",rows)
        manifest["partitions"][lang+"_withheld_lemmas"]=sorted(withheld)
    path=OUT/"manifest.json"
    path.write_text(json.dumps(manifest,ensure_ascii=False,sort_keys=True,indent=2),encoding="utf-8")
    print(json.dumps({k:v for k,v in manifest["partitions"].items() if not k.endswith("lemmas")},indent=2))
    print("manifest",sha(path.read_bytes()),flush=True)

if __name__=="__main__":main()
