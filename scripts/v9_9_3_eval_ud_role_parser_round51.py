#!/usr/bin/env python3
"""One-time official test evaluation of the selected frozen role parser."""
import json
import urllib.request
from pathlib import Path

import torch

from v9_9_3_prepare_ud_roles_round51 import ROOT, OUT, SOURCES, REVISION, read, sha
from v9_9_3_train_ud_role_parser_round51 import (
    ArcParser, Corpus, MANIFEST_SHA, checked, evaluate, metric,
)

FROZEN_SHA="989bb8807b07b5969c79a0a90f43c04c6ae5df5803bd715152061e287c0d463e"

def main():
    heads=ROOT/"target/round51/role-heads"
    frozen=json.loads(checked(heads/"frozen.json",FROZEN_SHA))
    if frozen["official_test_read"]:raise ValueError("Head not frozen before test")
    trainer=ROOT/"scripts/v9_9_3_train_ud_role_parser_round51.py"
    if sha(trainer.read_bytes())!=frozen["source_sha256"]:raise ValueError("Trainer identity changed")
    manifest=json.loads(checked(OUT/"manifest.json",MANIFEST_SHA))
    mapping=json.loads(checked(heads/"mapping.json",frozen["mapping_sha256"]))
    selected=frozen["selected"]
    weight=heads/f"seed-{selected}.pt"
    checked(weight,frozen["weights"][selected])
    model=ArcParser(len(mapping["vocab"])+3,len(mapping["labels"]),len(mapping["pos"]))
    model.load_state_dict(torch.load(weight,map_location="cpu",weights_only=True))
    output=ROOT/"target/round51/official-test"
    output.mkdir(parents=True,exist_ok=False)
    torch.set_num_threads(4)
    device="cuda" if torch.cuda.is_available() else "cpu"
    results={}
    for lang,(repo,prefix) in SOURCES.items():
        past=[]
        for part in ("train","dev_seen","dev_unseen"):
            past.extend(json.loads(x) for x in checked(OUT/f"{lang}-{part}.jsonl",manifest["partitions"][lang+"_"+part]["sha256"]).splitlines())
        known={r["text_sha256"] for r in past}
        # Include the original training file, even excluded predicate families,
        # in duplicate filtering. Exclusion does not count as training exposure.
        known.update(r["text_sha256"] for r in read(checked(OUT/f"{lang}-train.conllu",manifest["sources"][lang]["train"]["sha256"]),lang))
        fitted=[json.loads(x) for x in checked(OUT/f"{lang}-train.jsonl",manifest["partitions"][lang+"_train"]["sha256"]).splitlines()]
        fitted_lemmas={v for r in fitted for v in r["verb_lemmas"]}
        url=f"https://raw.githubusercontent.com/UniversalDependencies/UD_{repo}/{REVISION}/{prefix}-ud-test.conllu"
        with urllib.request.urlopen(url,timeout=60) as response:data=response.read(35_000_001)
        if len(data)>35_000_000 or not data.startswith(b"#"):raise ValueError("Invalid test source")
        path=output/f"{lang}-test.conllu"
        with path.open("xb") as f:f.write(data)
        all_rows=list(read(data,lang))
        rows=[r for r in all_rows if r["text_sha256"] not in known]
        if not rows:raise ValueError("Empty independent test subset")
        unseen={v for r in rows for v in r["verb_lemmas"] if v not in fitted_lemmas}
        corpus=Corpus(rows,mapping["vocab"],mapping["labels"],mapping["pos"])
        obs=evaluate(corpus,model,mapping["labels"],device,frozen["batch"])
        metrics=metric(obs,unseen)
        op=output/f"{lang}-observations.json"
        with op.open("x",encoding="utf-8") as f:json.dump(obs,f,ensure_ascii=False)
        results[lang]=dict(source=url,source_sha256=sha(data),observations_sha256=sha(op.read_bytes()),
            rows=len(rows),excluded_exact_duplicates=len(all_rows)-len(rows),metrics=metrics)
        print(lang,results[lang],flush=True)
    result=dict(frozen_sha256=FROZEN_SHA,selected=selected,results=results,development_only=True,
        promotion_eligible=False,source_sha256=sha(Path(__file__).read_bytes()),
        limitations=["Official test subset uses gold tokenization; dependency arcs are not semantic claims.",
        "Sentence duplicates filtered; complete cross-corpus document or paraphrase overlap not guaranteed.",
        "No runtime integration, no ALR decision accuracy or gate inference."])
    path=output/"results.json"
    with path.open("x",encoding="utf-8") as f:json.dump(result,f,sort_keys=True,indent=2)
    print("results",sha(path.read_bytes()),flush=True)

if __name__=="__main__":main()
