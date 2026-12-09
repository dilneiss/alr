#!/usr/bin/env python3
"""Mine actual high-scoring native program errors from FinQA TRAIN only.

All hard negatives must execute and disagree with the human answer.
Wrong-support same-answer derivations are recorded as ambiguous, not
declared false. No development examples are loaded before model freeze.
"""
import argparse,collections,json,subprocess
from pathlib import Path
from v9_9_3_train_numeric_compiler_round65 import ROOT,DIR,MANIFEST,checked,read,raw_eligible
from v9_9_3_train_joint_numeric_program_round66 import score_result,support
from v9_9_3_eval_native_program_round74 import GRAPH,GRAPH_SHA,WEIGHT,WEIGHT_SHA,EXE,sha,write_lines,write_json
OUT=ROOT/"target/round75"
EXE_SHA="38d46a9b4dfea4b7f78271f80bbd9479813cbc332dbdbd697fe09816bdb80b65"
def main():
    checked(EXE,EXE_SHA);checked(GRAPH,GRAPH_SHA);checked(WEIGHT,WEIGHT_SHA)
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    tr=[r for r in read(DIR/"train-text.jsonl",manifest["partitions"]["train"]["sha256"]) if r["eligible"] and raw_eligible(r)]
    OUT.mkdir(parents=True,exist_ok=False)
    write_json(OUT/"mine-freeze.json",dict(development_only=True,train_only=True,manifest_sha256=MANIFEST,graph_sha256=GRAPH_SHA,verifier_sha256=WEIGHT_SHA,binary_sha256=EXE_SHA,source_sha256=sha(Path(__file__).read_bytes()),rows=len(tr),official_validation_read=False,official_test_read=False))
    write_lines(OUT/"train-raw.jsonl",[dict(kind="raw",records=r["records"],question=r["question"]) for r in tr])
    with (OUT/"train-raw.jsonl").open("rb") as src,(OUT/"train-outputs.jsonl").open("xb") as dst,(OUT/"train-stderr.txt").open("xb") as err:
        subprocess.run([str(EXE),str(GRAPH),GRAPH_SHA,str(WEIGHT),WEIGHT_SHA],stdin=src,stdout=dst,stderr=err,check=True)
    stats=collections.Counter();result=[]
    with (OUT/"train-outputs.jsonl").open("rb") as f:
        for r,line in zip(tr,f,strict=True):
            v=json.loads(line);assert not v["semantic_verified"] and not v["action_authorized"]
            hard=[];ambiguous=[];valid=[]
            for c in v.get("candidates",[]):
                raw=c["replay"];p=c["proposal"]["program"]
                if not raw["final_source_spans"] or len(raw["used_steps"])!=len(p):continue
                if score_result(raw,r["gold_answer"]):
                    if support(r,raw)[1]:valid.append(p)
                    else:ambiguous.append(p)
                else:hard.append(p)
            stats.update(rows=1,hard=len(hard),ambiguous_same_result=len(ambiguous),correct_with_annotated_support=len(valid),rows_with_hard=bool(hard))
            result.append(dict(id=r["id"],hard=hard,ambiguous=ambiguous,correct_with_annotated_support=valid))
    write_json(OUT/"hard-negatives.json",dict(metrics=dict(stats),observations=result,inputs_sha256=sha((OUT/"train-raw.jsonl").read_bytes()),outputs_sha256=sha((OUT/"train-outputs.jsonl").read_bytes())))
    print("train mining",dict(stats),sha((OUT/"hard-negatives.json").read_bytes()),flush=True)
if __name__=="__main__":main()
