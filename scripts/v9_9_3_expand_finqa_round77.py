#!/usr/bin/env python3
"""Additional human FinQA table+text training. Preserve the frozen company split.

Serialize ALL table cells with their headers; never use gold retrieval as an
inference input. Gold indices are used only to bind annotated operands and
supervise source selection. Do not open official validation or test.
"""
import collections,decimal,json
from v9_9_3_freeze_numeric_programs_round65 import ROOT,DIR,SOURCE,sha,spans,program,MAX_CANDIDATES
from v9_9_3_train_numeric_compiler_round65 import raw_eligible
OUT=ROOT/"target/round77/finqa-expanded-v2"
def main():
    raw=(DIR/"train.json").read_bytes();assert sha(raw)==SOURCE
    original=json.loads(raw)
    old=json.loads((DIR/"manifest.json").read_bytes())
    assert sha((DIR/"train-text.jsonl").read_bytes())==old["partitions"]["train"]["sha256"]
    assert sha((DIR/"dev-text.jsonl").read_bytes())==old["partitions"]["dev"]["sha256"]
    prev_train=[json.loads(l) for l in (DIR/"train-text.jsonl").read_bytes().splitlines()]
    prev_dev=[json.loads(l) for l in (DIR/"dev-text.jsonl").read_bytes().splitlines()]
    dev_companies={r["company"] for r in prev_dev}
    dev_ids={r["id"] for r in prev_dev}
    train=list(prev_train);dev=[];reject=collections.Counter()
    def key(r):
        return sha((" ".join(r["question"].casefold().split())+"\0"+"\n".join(t["text"] for t in r["records"])).encode())
    for r in original:
        qa=r["qa"];gold=qa["gold_inds"]
        if not gold or not any(k.startswith("table_") for k in gold):continue
        company=r["id"].split("/",1)[0]
        records=[dict(id=f"text_{i}",text=t) for i,t in enumerate(r["pre_text"]+r["post_text"])]
        table=r["table"]
        if not table:reject["empty table"]+=1;continue
        header=table[0]
        # Deterministic, unfiltered textual representation of original cells.
        # Retain row/cell coordinates as provenance, including headers.
        for i,cells in enumerate(table):
            parts=[];locations=[];offset=0
            for j,cell in enumerate(cells):
                name=str(header[j]) if j<len(header) and header[j] else "unnamed column"
                prefix=f"{name}: " if i>0 and j>0 else ("row: " if i>0 else "header: ")
                fragment=prefix+str(cell)
                if parts:offset+=len(" ; ".encode())
                if i>0 and j>0 and j<len(header) and header[j]:
                    locations.append(dict(row=0,column=j,utf8_range=[offset,offset+len(name.encode())],cell=name))
                start=offset+len(prefix.encode());end=start+len(str(cell).encode())
                locations.append(dict(row=i,column=j,utf8_range=[start,end],cell=str(cell)))
                parts.append(fragment);offset+=len(fragment.encode())
            records.append(dict(id=f"table_{i}",text=" ; ".join(parts),cells=locations))
        records.append(dict(id="question",text=qa["question"]))
        for rec in records:rec["sha256"]=sha(rec["text"].encode())
        nums=[dict(record=i,**n) for i,rec in enumerate(records) for n in spans(rec["text"])]
        row=dict(id=r["id"],company=company,question=qa["question"],records=records,numbers=nums,gold_answer=qa["exe_ans"],gold_support=sorted(gold),program=None,eligible=False)
        try:
            if not 1<=len(nums)<=MAX_CANDIDATES:raise ValueError("number budget")
            steps=program(qa["program"])
            for step in steps:
                for a in step["args"]:
                    if a["kind"]!="number":continue
                    options=[i for i,n in enumerate(nums) if decimal.Decimal(n["value"])==decimal.Decimal(a["value"]) and records[n["record"]]["id"] in set(gold)|{"question"}]
                    if not options:raise ValueError("unbound operand")
                    a["pointers"]=options
            row.update(program=steps,eligible=True)
        except (ValueError,decimal.InvalidOperation) as e:reject[str(e)]+=1
        # Apply the SAME deterministic company rule also to previously unseen
        # companies. Never move a reserved company into training.
        if int(sha(("company:"+company).encode())[:8],16)%5==0:
            dev.append(row)
        else:
            assert company not in dev_companies
            train.append(row)
    keys={key(r) for r in prev_dev+dev}
    train=[r for r in train if key(r) not in keys]
    assert not {r["company"] for r in train}&{r["company"] for r in prev_dev+dev}
    assert not {r["id"] for r in train}&(dev_ids|{r["id"] for r in dev})
    assert len({r["id"] for r in train})==len(train)
    OUT.mkdir(parents=True,exist_ok=False)
    manifest=dict(development_only=True,official_validation_read=False,official_test_read=False,source_sha256=SOURCE,previous_manifest_sha256=sha((DIR/"manifest.json").read_bytes()),source_script_sha256=sha(__import__("pathlib").Path(__file__).read_bytes()),reject=dict(reject),partitions={})
    for name,rows in [("train",train),("dev-tables",dev)]:
        p=OUT/(name+".jsonl")
        with p.open("xb") as f:
            for row in rows:f.write(json.dumps(row,ensure_ascii=False,sort_keys=True).encode()+b"\n")
        manifest["partitions"][name]=dict(rows=len(rows),eligible=sum(r["eligible"] and raw_eligible(r) for r in rows),companies=len({r["company"] for r in rows}),sha256=sha(p.read_bytes()))
    (OUT/"manifest.json").write_text(json.dumps(manifest,sort_keys=True,indent=2),encoding="utf8")
    print(manifest,sha((OUT/"manifest.json").read_bytes()),flush=True)
if __name__=="__main__":main()
