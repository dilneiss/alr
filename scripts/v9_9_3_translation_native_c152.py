"""C152 native ALRLT001 scoring parity on the exposed C133 development split."""
from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import struct
import subprocess
import time
from pathlib import Path

import numpy as np
import psutil
from sklearn.feature_extraction.text import TfidfVectorizer

from v9_9_3_translation_c150 import Translation, tokens, best, standardized, VIEWS
from v9_9_3_translation_binary_c151 import unpack, CAPTURE_SHA
from v9_9_3_inner_split_c133 import ROOT, PINS, DOMAINS, PER_CLASS, canonical_inventory, canonical_role_digests, verify_role_document
from v9_9_3_contextual_anchors_c134 import read, write, sha, require, verify_pins
from v9_9_3_build_evidence import source_snapshot

SNAPSHOT="39110626f7bbd8a7f4996365912ffdbea6fcf9194fc0beec2ffcc654636e39c2"
BINARY_SHA="390e3aaa4df285dc912bf52396a0dc074a8a21308da0d22855a6e1a98361987d"
REPORT_SHA="ff7fc9dcbb79852fe7401f450979c7d6223d0f28da0394475387666626edfba7"
LEXICAL_SHA="73acfb8db7161920f7d17c43f8a7a5142106352c4659e6fe40df9b45616e68f0"


def invoke(argv):
    return subprocess.run([str(x) for x in argv],cwd=ROOT,capture_output=True,text=True,encoding="utf8",errors="replace",check=True)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--sha2",type=Path,required=True)
    p.add_argument("--out-dir",type=Path,required=True)
    a=p.parse_args()
    require(not a.out_dir.exists(),"output exists")
    out=a.out_dir.resolve();out.mkdir(parents=True,exist_ok=False)
    artifact=ROOT/"target/c151-translation-binary/translation.alrlt"
    c151=ROOT/"target/c151-translation-binary/report.json"
    capture=ROOT/"data/audit/v9/v9.9.3/translation-c150.json"
    lex_path=ROOT/"target/c150-translation/lexical.json"
    selection_path=ROOT/"target/c133-inner-split/inner-selection.json"
    manifest_path=ROOT/"target/c133-inner-split/manifest.json"
    rust=ROOT/"scripts/c152_translation_probe.rs"
    manifest=read(manifest_path)
    pins={artifact:BINARY_SHA,c151:REPORT_SHA,capture:CAPTURE_SHA,lex_path:LEXICAL_SHA,
          manifest_path:sha(manifest_path),selection_path:manifest["files"]["inner-selection.json"],
          rust:sha(rust),Path(__file__).resolve():sha(Path(__file__)),a.sha2.resolve():sha(a.sha2),
          **{ROOT/r:h for r,h in PINS.items()}}
    require(source_snapshot()==SNAPSHOT,"source drift")
    verify_pins(pins)
    data,_=canonical_inventory();canonical=canonical_role_digests(data);del data
    require(manifest["canonical_role_sha256"]==canonical and manifest["inputs"]==PINS,"noncanonical split")
    selection=verify_role_document(read(selection_path),"inner-selection",canonical)
    expected=read(capture)["observations"]
    weights=unpack(artifact.read_bytes())
    model=Translation();model.background=weights["background"];model.table=weights["table"]
    lex=read(lex_path)
    lexical=TfidfVectorizer(tokenizer=tokens,token_pattern=None,lowercase=False,ngram_range=(1,2),sublinear_tf=True,vocabulary=lex["vocabulary"])
    lexical.idf_=np.asarray(lex["idf"],dtype=np.float64)
    exe=out/"probe.exe"
    argv=["rustc","--edition=2021","-C","opt-level=3","-L","dependency="+str(a.sha2.resolve().parent),"--extern","sha2="+str(a.sha2.resolve()),str(rust),"-o",str(exe)]
    result=invoke(argv)
    (out/"build.log").write_text(result.stdout+result.stderr,encoding="utf8")
    pins[exe]=sha(exe)
    raw=artifact.read_bytes()
    body=raw[:-32]
    cases={"checksum":raw[:-1]+bytes([raw[-1]^1]),
           "truncated":body[:-1]+hashlib.sha256(body[:-1]).digest(),
           "trailing":body+b"x"+hashlib.sha256(body+b"x").digest()}
    altered=bytearray(body);struct.pack_into("<I",altered,8,100001)
    cases["oversized_vocabulary"]=bytes(altered)+hashlib.sha256(altered).digest()
    denials={}
    for name,blob in cases.items():
        path=out/(name+".alrlt");path.write_bytes(blob)
        process=subprocess.run([str(exe),str(path)],cwd=ROOT,capture_output=True,text=True,encoding="utf8",errors="replace")
        require(process.returncode==1 and bool(process.stderr.strip()),"invalid artifact accepted")
        denials[name]=process.stderr.strip()
    pairs=[];groups=[]
    for domain in DOMAINS:
        classes=sorted((g for g in selection if g["domain"]==domain),key=lambda g:g["label"])
        rows=[r for g in classes for r in g["queries"]]
        queries=[r["text"] for r in rows]
        qmat=lexical.transform(queries)
        gold=np.repeat(np.arange(len(classes)),PER_CLASS)
        for view in VIEWS:
            desc=[g["descriptions"][view] for g in classes]
            direct=(qmat @ lexical.transform(desc).T).toarray()
            for i,(row,g) in enumerate(zip(rows,gold)):
                begin=len(pairs)
                pairs.extend((row["text"],d) for d in desc)
                groups.append((domain+":"+view,row["id"],int(g),begin,len(pairs),direct[i]))
    pair_file=out/"pairs.tsv"
    pair_file.write_text("".join(" ".join(tokens(q))+"\t"+" ".join(tokens(d))+"\n" for q,d in pairs),encoding="utf8",newline="\n")
    pins[pair_file]=sha(pair_file)
    start=time.perf_counter()
    python_scores=np.array([model.score(q,d) for q,d in pairs])
    python_us=(time.perf_counter()-start)*1e6/len(pairs)
    scores_file=out/"native-scores.tsv"
    with scores_file.open("xb") as stdout,(out/"native-stderr.log").open("xb") as stderr:
        child=subprocess.Popen([str(exe),str(artifact),str(pair_file)],cwd=ROOT,stdout=stdout,stderr=stderr)
        samples=[]
        proc=psutil.Process(child.pid)
        deadline=time.monotonic()+120
        while child.poll() is None:
            try:
                info=proc.memory_info()
                samples.append(getattr(info,"peak_wset",info.rss))
            except psutil.Error:
                pass
            if time.monotonic()>deadline:
                child.kill();child.wait();raise RuntimeError("probe timeout")
            time.sleep(.005)
        require(child.returncode==0,"native probe failed")
    lines=scores_file.read_text(encoding="utf8").splitlines()
    load=float(lines[0].split("\t")[1])
    times=list(map(float,lines[1].split("\t")[1].split(",")))
    native=np.array(list(map(float,lines[2:])))
    require(native.shape==python_scores.shape and np.isfinite(native).all(),"score inventory mismatch")
    max_error=float(np.max(np.abs(native-python_scores)))
    require(max_error<=1e-10,"score parity failed")
    replay={}
    for view,ident,g,start,end,direct in groups:
        translated=native[start:end]
        replay.setdefault(view,[]).append(dict(id=ident,gold=g,direct=best(direct),translation=best(translated),blend=best(standardized(direct)+standardized(translated))))
    require(replay==expected,"ranking parity failed")
    require(source_snapshot()==SNAPSHOT,"source drift")
    verify_pins(pins)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,inputs={str(k):v for k,v in pins.items()},
                compiler=invoke(["rustc","--version"]).stdout.strip(),build_argv=argv,
                score_pairs=len(pairs),rankings=len(groups),changed_rankings=0,max_abs_error=max_error,
                native_load_us=load,native_batch_mean_us_per_pair=times,native_median_batch_mean_us_per_pair=statistics.median(times),
                python_single_batch_mean_us_per_pair=python_us,native_sampled_peak_working_set_bytes=max(samples) if samples else None,
                memory_samples=len(samples),native_scores_sha256=sha(scores_file),invalid_artifacts_rejected=denials,
                limitations=["Pretokenized translation component only; Python TF-IDF and tokenization retained.",
                             "Native batch-average timings, not request tail latency. Sampled peak process working set includes probe and input buffers.",
                             "Previously exposed C133 development rows; no accuracy gain, production integration or gate credit."])
    write(out/"report.json",report)
    print(json.dumps({k:v for k,v in report.items() if k not in ("inputs","build_argv")}),flush=True)


if __name__=="__main__":
    main()
