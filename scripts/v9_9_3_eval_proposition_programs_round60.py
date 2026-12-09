#!/usr/bin/env python3
"""Execute learned formula hypotheses and separately annotated oracle in Rust.

No gold answer or gold formula enters either learned prediction path.
Oracle is a separately labeled diagnostic; logical entailment conditional on
an unverified learned program is not a verified natural-language answer.
"""
import collections
import json
import subprocess
import tempfile
from pathlib import Path
from v9_9_3_freeze_propositions_round59 import DIR,ROOT,sha
from v9_9_3_eval_decisions_research import run_scenario,research_binding

MANIFEST="6685161e0b3a39e890e5ea05583c2da6272fb854716fcb93b52ed501bcb94198"
REPORTS={"pointer-101":"41ac2aab59eea71e433ea2000a8bf33556a34df52a2ace3b82aa8868ae6af610","abstract-104":"60c38b85c36f10405d9b4261f39556cd3a2aa7db01780ddfc6ad709120178bec"}
BASE=ROOT/"target/round59"
EXE=ROOT/"target/research/examples/proposition_program_replay.exe"
MODEL=ROOT/"models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1"
MODEL_SHA="5dd2ca84c7b233aa6578b025c9259869f7e79391ce3236106a07fc9e56e261c8"
CONTROLS={
    "56a":("target/round56/56a-alr.exe","b7c7b239e420bada485dc5a7c96ea56124472cc1b6b64eb5edb56ae944edee3a"),
    "378bcea":("target/round59/baseline-cargo/research/alr.exe","112629e462d1927768f3d4b79da090e1b54d9def62bb003dfde7c6c20f61637d"),
    "50f":("target/round50/50f-alr.exe","2732201547dc93bfd1ea68688afebd9e46fd6da4184591bafc95b63e90d08015"),
    "47b":("target/round47/47b-alr.exe","626c4f9e289cd53926c78b733a2b5248e1fd7720ee3738cece812dd394e11c02")
}
GOLD={"True":"true","False":"false","Uncertain":"unknown"}

def checked(p,d):
    raw=p.read_bytes()
    if sha(raw)!=d:raise ValueError(f"Hash mismatch {p}")
    return raw

def named(ast):
    if ast[0]=="atom":
        return [f"a{len(ast[2])}","n:"+ast[1]]+[f"v{a}" if k=="v" else "n:"+a for k,a in ast[2]]
    return [ast[0]]+[t for n in ast[1:] for t in named(n)]

def source(r,program,id):
    return dict(id=id,text=r["text"],sha256=sha(r["text"].encode()),program=program)

def summarize(obs):
    return dict(n=len(obs),correct=sum(x["correct"] for x in obs),status=dict(collections.Counter(x["state"] for x in obs)),
        confusion={g:dict(collections.Counter(x["state"] for x in obs if x["gold"]==g)) for g in ("true","false","unknown")},
        decisive_correct=sum(x["correct"] and x["state"] in ("true","false") for x in obs))

def main():
    import argparse
    p=argparse.ArgumentParser();p.add_argument("--native",action="store_true");a=p.parse_args()
    manifest=json.loads(checked(DIR/"manifest.json",MANIFEST))
    def rows(name):
        return [json.loads(l) for l in checked(DIR/f"{name}.jsonl",manifest["partitions"][name]["sha256"]).splitlines()]
    sentences={r["id"]:r for r in rows("dev-sentences")};cases=rows("dev-cases")
    out=BASE/"program-evaluation";out.mkdir(exist_ok=True)
    if not a.native:
        variants={}
        for key,h in REPORTS.items():
            r=json.loads(checked(BASE/key/"results.json",h))
            checked(BASE/key/"weights.pt",r["weights_sha256"])
            variants[key]={o["id"]:o["prediction"]["executable"] if o["prediction"] else None for o in r["observations"]}
            assert set(variants[key])==set(sentences)
        variants["annotation_oracle"]={k:named(r["ast"]) if "ast" in r else None for k,r in sentences.items()}
        variants["anchored_annotation_oracle"]={k:r["program"] for k,r in sentences.items()}
        raw=EXE.read_bytes();exe_sha=sha(raw);metrics={}
        for kind,progs in variants.items():
            obs=[];payload=[];mapped=[]
            for c in cases:
                row=dict(id=c["id"],story=c["story"],gold=GOLD[c["gold"]])
                obs.append(row)
                keys=c["premises"]+[c["claim"]]
                if any(not progs[k] for k in keys) or (kind=="anchored_annotation_oracle" and not c["oracle_anchored"]):
                    row.update(state="missing_program",correct=False);continue
                premise=[source(sentences[k],progs[k],f"e{i}") for i,k in enumerate(c["premises"])]
                claim=source(sentences[c["claim"]],progs[c["claim"]],"q")
                payload.append(dict(mode="annotation_oracle" if kind=="annotation_oracle" else "source",primitive="noul",premises=premise,claims=[claim]));mapped.append(row)
            inp="".join(json.dumps(x,ensure_ascii=False)+"\n" for x in payload).encode()
            proc=subprocess.run([str(EXE)],input=inp,capture_output=True,check=True)
            results=[json.loads(l) for l in proc.stdout.splitlines()]
            if len(results)!=len(mapped):raise ValueError("replay count")
            for row,r in zip(mapped,results,strict=True):
                if r.get("semantic_verified") is not False or r.get("action_authorized") is not False:raise ValueError("unsafe replay result")
                state=r.get("states",[r["status"]])[0]
                row.update(state=state,correct=state==row["gold"],raw=r)
            metrics[kind]=summarize(obs)
            dest=out/(kind+".json")
            with dest.open("x",encoding="utf8") as f:json.dump(dict(metrics=metrics[kind],input_sha256=sha(inp),binary_sha256=exe_sha,observations=obs),f,ensure_ascii=False,sort_keys=True)
            print(kind,metrics[kind],flush=True)
        assert sha(EXE.read_bytes())==exe_sha
        with (out/"summary.json").open("x",encoding="utf8") as f:json.dump(dict(development_only=True,official_validation_read=False,manifest_sha256=MANIFEST,binary_sha256=exe_sha,metrics=metrics),f,sort_keys=True,indent=2)
        return
    checked(MODEL,MODEL_SHA)
    for key,(rel,digest) in CONTROLS.items():
        binary=ROOT/rel;checked(binary,digest);obs=[]
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"request.json"
            for c in cases:
                req=dict(profile="balanced",reference_time="2026-01-01T00:00:00Z",
                    evidence=[dict(id=f"e{i}",excerpt=sentences[k]["text"],trust_tier="verified_internal") for i,k in enumerate(c["premises"])],
                    questions={"q":dict(type="noul",proposition=sentences[c["claim"]]["text"])})
                path.write_text(json.dumps(req,ensure_ascii=False),encoding="utf8")
                response=run_scenario(binary,dict(id=c["id"],path=path),MODEL)
                if not response["ok"]:raise ValueError(response["error"])
                bound,why=research_binding(response["response"],MODEL_SHA,req["questions"])
                if not bound:raise ValueError(why)
                answer=response["response"]["answers"]["q"];state=answer.get("state","UNKNOWN").lower()
                gold=GOLD[c["gold"]]
                obs.append(dict(id=c["id"],story=c["story"],gold=gold,state=state,correct=state==gold,raw=answer))
        checked(binary,digest);checked(MODEL,MODEL_SHA)
        dest=out/(key+"-native.json")
        result=dict(binary_sha256=digest,model_sha256=MODEL_SHA,metrics=summarize(obs),observations=obs)
        with dest.open("x",encoding="utf8") as f:json.dump(result,f,ensure_ascii=False,sort_keys=True)
        print(key,result["metrics"],flush=True)
if __name__=="__main__":main()
