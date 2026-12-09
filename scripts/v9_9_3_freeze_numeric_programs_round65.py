#!/usr/bin/env python3
"""Freeze text-only human arithmetic program supervision from FinQA train.

The model will see every original pre/post text record and the question,
never annotated gold retrieval or answer during inference. The corpus
subset is selected using train annotations; it is not the official test.
"""
import collections,decimal,hashlib,json,re
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
DIR=ROOT/"target/round65/finqa"
SOURCE="49f237eb9779b569473b26b08048867d04635a7cc39ad6a7a5664c55bb428db6"
CONSTANTS=tuple(range(11))+(-1,100,1000,100000,1000000)
OPS=("add","subtract","multiply","divide","greater")
# Restrict to complete English numeric tokens, preserving sign and percent.
NUM=re.compile(r"(?<![\w.,+\-])[-+]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?%?(?![\w%+\-]|\.\d|,\d)",re.ASCII)
MAX_CANDIDATES=96
def sha(b):return hashlib.sha256(b).hexdigest()
def decimal_value(s):
    s=s.replace(",","")
    percent=s.endswith("%")
    v=decimal.Decimal(s[:-1] if percent else s)
    return v/100 if percent else v
def spans(text):
    offsets=[0]
    for ch in text:offsets.append(offsets[-1]+len(ch.encode()))
    return [dict(start=offsets[m.start()],end=offsets[m.end()],surface=m.group(),value=str(decimal_value(m.group())),char_start=m.start(),char_end=m.end()) for m in NUM.finditer(text)]
def program(raw):
    steps=[];pos=0
    for m in re.finditer(r"([a-z_]+)\(([^,()]+),\s*([^,()]+)\)",raw):
        if raw[pos:m.start()].strip(" ,"):raise ValueError("parse gap")
        op=m[1];a=m[2].strip();b=m[3].strip()
        if op not in OPS:raise ValueError("unsupported op")
        args=[]
        for t in (a,b):
            if t.startswith("#"):
                i=int(t[1:])
                if not 0<=i<len(steps):raise ValueError("forward ref")
                args.append(dict(kind="step",index=i))
            elif t.startswith("const_"):
                v=int(t[6:].replace("m","-"))
                if v not in CONSTANTS:raise ValueError("constant")
                args.append(dict(kind="constant",value=v))
            else:
                args.append(dict(kind="number",value=str(decimal_value(t))))
        steps.append(dict(op=op,args=args));pos=m.end()
    if raw[pos:].strip(" ,") or not 1<=len(steps)<=6:raise ValueError("program length")
    if any(s["op"]=="greater" for s in steps[:-1]):raise ValueError("boolean intermediate")
    return steps

def main():
    path=DIR/"train.json";assert sha(path.read_bytes())==SOURCE
    source=json.loads(path.read_bytes());rows=[];reject=collections.Counter()
    for r in source:
        qa=r["qa"]
        if not qa["gold_inds"] or not all(k.startswith("text_") for k in qa["gold_inds"]):continue
        # Questions from the same company are reserved together. Do not
        # use official development/test at all.
        company=r["id"].split("/",1)[0]
        records=[dict(id=f"text_{i}",text=t) for i,t in enumerate(r["pre_text"]+r["post_text"])]
        records.append(dict(id="question",text=qa["question"]))
        for rec in records:rec["sha256"]=sha(rec["text"].encode())
        nums=[]
        for i,rec in enumerate(records):
            for n in spans(rec["text"]):nums.append(dict(record=i,**n))
        row=dict(id=r["id"],company=company,question=qa["question"],records=records,numbers=nums,gold_answer=qa["exe_ans"],gold_support=sorted(qa["gold_inds"]),program=None,eligible=False)
        try:
            if not 1<=len(nums)<=MAX_CANDIDATES:raise ValueError("number budget")
            steps=program(qa["program"])
            for step in steps:
                for a in step["args"]:
                    if a["kind"]!="number":continue
                    options=[i for i,n in enumerate(nums) if decimal.Decimal(n["value"])==decimal.Decimal(a["value"]) and records[n["record"]]["id"] in set(row["gold_support"])|{"question"}]
                    if not options:raise ValueError("unbound operand")
                    a["pointers"]=options
            row.update(program=steps,eligible=True)
        except (ValueError,decimal.InvalidOperation) as e:reject[str(e)]+=1
        rows.append(row)
    # Exact normalized text duplicates between company groups are excluded
    # from training entirely. Retain all dev cases including unsupported.
    dev=[r for r in rows if int(sha(("company:"+r["company"]).encode())[:8],16)%5==0]
    keys={sha((" ".join(r["question"].casefold().split())+"\0"+"\n".join(t["text"] for t in r["records"])).encode()) for r in dev}
    train=[r for r in rows if r["company"] not in {q["company"] for q in dev} and sha((" ".join(r["question"].casefold().split())+"\0"+"\n".join(t["text"] for t in r["records"])).encode()) not in keys]
    assert not {r["company"] for r in train}&{r["company"] for r in dev}
    manifest=dict(source_sha256=SOURCE,revision="0f16e2867befa6840783e58be38c9efb9229d742",source="https://github.com/czyssrs/FinQA",license="MIT repository; retain attribution",development_only=True,official_validation_read=False,official_test_read=False,reject=dict(reject),partitions={})
    for name,rs in [("train",train),("dev",dev)]:
        p=DIR/(name+"-text.jsonl")
        with p.open("xb") as f:
            for row in rs:f.write(json.dumps(row,ensure_ascii=False,sort_keys=True).encode()+b"\n")
        manifest["partitions"][name]=dict(rows=len(rs),eligible=sum(r["eligible"] for r in rs),companies=len({r["company"] for r in rs}),sha256=sha(p.read_bytes()))
    p=DIR/"manifest.json"
    with p.open("x",encoding="utf8") as f:json.dump(manifest,f,sort_keys=True,indent=2)
    print(manifest["partitions"],"reject",reject,"manifest",sha(p.read_bytes()),flush=True)
if __name__=="__main__":main()
