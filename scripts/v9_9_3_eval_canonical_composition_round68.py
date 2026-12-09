#!/usr/bin/env python3
"""Replay frozen learned programs through the complete canonical request.

Corpus theory grouping is represented with explicitly synthetic shared scope.
It is not a claim about publication dates or real entity identity. All controls
receive the same wrapped request. Development-only, never production.
"""
import argparse,collections,json,subprocess,tempfile
from pathlib import Path
from v9_9_3_eval_proposition_programs_round60 import ROOT,DIR,MANIFEST,CONTROLS,MODEL,MODEL_SHA,GOLD,checked,sha,run_scenario,research_binding
OUT=ROOT/"target/round68/canonical-evaluation"
EXE=ROOT/"target/round68/compositional-question-v3.exe"
R64="9323f9862eabd5f8dab2ca0aa4f7909cf322179dd8bf1a427c7db7b6818f6995"
R66="f006fc9fc024a5e0ba8e3851b9feeb005d0213422eac007e8c4390cbfde6df88"
R67="ad30eab250860e28fc37bf7bb45033458d838d38f217e8ff1ab74843c341d3ae"
R65MAN="80654cf25f33a1bb2f4688bf2b4a5d8ec46ee80ae3f97c554dab09f463780d28"
def replay(rows,prepare=False):
    raw="".join(json.dumps(r,ensure_ascii=False)+"\n" for r in rows).encode()
    p=subprocess.run([str(EXE)]+(["--prepare"] if prepare else []),input=raw,capture_output=True,check=True)
    result=[json.loads(l) for l in p.stdout.splitlines()]
    assert len(result)==len(rows)
    return result
def wrapper(records,claim,case_id):
    # This metadata comes solely from the benchmark's supplied theory grouping.
    sid="research-theory-"+sha(case_id.encode())[:16]
    return dict(subject=dict(id=sid),profile="balanced",reference_time="2026-01-01T00:00:00Z",
        evidence=[dict(id=r["id"],excerpt=r["text"],subject_id=sid,trust_tier="verified_internal",valid_from="2025-01-01T00:00:00Z",valid_until="2027-01-01T00:00:00Z") for r in records],
        questions={"q":dict(type="noul",proposition=claim)})
def source_list(inv):return [dict(evidence_id=s["evidence_id"],sha256=s["sha256"]) for s in inv["sources"]]
def logical_hypothesis(inv,programs,claim):
    if len(inv["alternatives"])!=1 or not claim:return None
    a=inv["alternatives"][0];ls=[]
    for s in inv["sources"]:
        p=programs.get(s["evidence_id"])
        if p is None:return None
        ls.append(dict(evidence_id=s["evidence_id"],token_ranges=s["token_ranges"],program=p))
    return dict(mode="source",logical_sources=ls,alternatives=[dict(description_sha256=a["description_sha256"],expression=dict(kind="logic",token_ranges=a["token_ranges"],program=claim))])
def conditional(row):
    if "hypotheses" not in row:return row.get("status","invalid")
    if row["consensus_option"] is not None:return "true" if row["consensus_option"]==0 else "false"
    states=[h["alternatives"][0]["state"] for h in row["hypotheses"]]
    return states[0] if all(s==states[0] for s in states) and states[0]!="true" and states[0]!="false" else row["consensus_status"]
def stats(obs):
    return dict(rows=len(obs),correct=sum(r["correct"] for r in obs),decisive_correct=sum(r["correct"] and r["state"] in ("true","false") for r in obs),wrong_decisive=sum(not r["correct"] and r["state"] in ("true","false") for r in obs),
        native_agreement=sum(r.get("raw",{}).get("native_agreement",False) for r in obs),states=dict(collections.Counter(r["state"] for r in obs)))
def evaluate(cases,variant,make):
    frames=[dict(request=c["request"],question_id="q") for c in cases]
    inventories=replay(frames,True);payload=[];positions=[];obs=[]
    for i,(c,frame,inv) in enumerate(zip(cases,frames,inventories,strict=True)):
        row=dict(id=c["id"],gold=c["gold"],state=inv.get("status","missing_program"),correct=False)
        obs.append(row)
        if "sources" not in inv:row["inventory_error"]=inv.get("error");continue
        h=make(c,inv)
        if not h:continue
        payload.append(dict(frame,sources=source_list(inv),hypotheses=h));positions.append(i)
    results=replay(payload)
    for i,r in zip(positions,results,strict=True):
        assert r["semantic_verified"] is False and r["action_authorized"] is False
        state=conditional(r);obs[i].update(state=state,correct=state==obs[i]["gold"],raw=r)
    report=dict(development_only=True,promotion_eligible=False,variant=variant,binary_sha256=sha(EXE.read_bytes()),metrics=stats(obs),observations=obs)
    (OUT/(variant+"-inputs.jsonl")).write_bytes("".join(json.dumps(p,ensure_ascii=False)+"\n" for p in payload).encode())
    with (OUT/(variant+".json")).open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
    print(variant,report["metrics"],flush=True)
    return obs
def controls(cases,prefix):
    for name,(rel,digest) in CONTROLS.items():
        binary=ROOT/rel;checked(binary,digest);checked(MODEL,MODEL_SHA);obs=[]
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"request.json"
            for c in cases:
                req=c["request"];path.write_text(json.dumps(req,ensure_ascii=False),encoding="utf8")
                r=run_scenario(binary,dict(id=c["id"],path=path),MODEL)
                if not r["ok"]:raise ValueError(r["error"])
                valid,why=research_binding(r["response"],MODEL_SHA,req["questions"])
                if not valid:raise ValueError(why)
                answer=r["response"]["answers"]["q"];state=answer.get("state","UNKNOWN").lower()
                obs.append(dict(id=c["id"],gold=c["gold"],state=state,correct=state==c["gold"],raw=answer))
        checked(binary,digest)
        report=dict(development_only=True,binary_sha256=digest,model_sha256=MODEL_SHA,metrics=stats(obs),observations=obs)
        with (OUT/(prefix+"-"+name+".json")).open("x",encoding="utf8") as f:json.dump(report,f,ensure_ascii=False,sort_keys=True)
        print(prefix,name,report["metrics"],flush=True)
def folio():
    m=json.loads(checked(DIR/"manifest.json",MANIFEST))
    rows={r["id"]:r for r in (json.loads(l) for l in checked(DIR/"dev-sentences.jsonl",m["partitions"]["dev-sentences"]["sha256"]).splitlines())}
    c=[json.loads(l) for l in checked(DIR/"dev-cases.jsonl",m["partitions"]["dev-cases"]["sha256"]).splitlines()]
    result=[]
    for x in c:
        rec=[dict(id=f"e{i}",text=rows[k]["text"]) for i,k in enumerate(x["premises"])]
        result.append(dict(id=x["id"],gold=GOLD[x["gold"]],keys=x["premises"],claim=x["claim"],request=wrapper(rec,rows[x["claim"]]["text"],x["id"])))
    r=json.loads(checked(ROOT/"target/round64/program-evaluation/graph/results.json",R64))
    return result,{x["id"]:x for x in r["programs"]}
def numeric():
    d=ROOT/"target/round65/finqa";m=json.loads(checked(d/"manifest.json",R65MAN))
    rows=[json.loads(l) for l in checked(d/"dev-text.jsonl",m["partitions"]["dev"]["sha256"]).splitlines()]
    r=json.loads(checked(ROOT/"target/round66/joint-program/results.json",R66));v=json.loads(checked(ROOT/"target/round67/tree/results.json",R67))
    old={x["id"]:x for x in r["observations"]};new={x["id"]:x for x in v["observations"]}
    out=[]
    for x in rows:
        if not isinstance(x["gold_answer"],str) or x["gold_answer"].casefold() not in ("yes","no"):continue
        assert x["records"][-1]["id"]=="question"
        out.append(dict(id=x["id"],gold="true" if x["gold_answer"].casefold()=="yes" else "false",records=x["records"],request=wrapper(x["records"][:-1],x["question"],x["id"]),old=old[x["id"]]["selected"],new=new[x["id"]]["selected"]))
    return out
def numeric_hypothesis(c,inv,selected):
    if not selected:return None
    p=selected["proposal"]["program"]
    if not p or p[-1]["op"]!="greater":return None
    # The canonical inventory may reorder evidence. Rebind by record id,
    # never by accidental matching position or by matching numeric value.
    ids={r["evidence_id"]:i for i,r in enumerate(inv["sources"])}
    a=inv["alternatives"][0];new=[]
    for step in p:
        args=[]
        for operand in step["args"]:
            v=operand.copy()
            if v["kind"]=="source":
                r=c["records"][v["record"]]
                if r["id"]=="question":v["record"]=len(ids)
                elif r["id"] in ids:v["record"]=ids[r["id"]]
                else:return None
            args.append(v)
        new.append(dict(op=step["op"],args=args))
    return dict(mode="source",logical_sources=[],alternatives=[dict(description_sha256=a["description_sha256"],expression=dict(kind="numeric",program=new))])
def main():
    ap=argparse.ArgumentParser();ap.add_argument("--native",action="store_true");a=ap.parse_args()
    OUT.mkdir(parents=True,exist_ok=True)
    cases,programs=folio()
    nums=numeric()
    if a.native:
        controls(cases,"folio-native");controls(nums,"numeric-native");return
    for kind in ("singleton","whole_span","both"):
        def make(c,inv):
            variants=("singleton","whole_span") if kind=="both" else (kind,)
            hs=[logical_hypothesis(inv,{f"e{i}":programs[k][v] for i,k in enumerate(c["keys"])},programs[c["claim"]][v]) for v in variants]
            return hs if all(h is not None for h in hs) else None
        evaluate(cases,"folio-"+kind,make)
    for kind in ("old","new","both"):
        def make(c,inv):
            variants=("old","new") if kind=="both" else (kind,)
            hs=[numeric_hypothesis(c,inv,c[v]) for v in variants]
            return hs if all(h is not None for h in hs) else None
        evaluate(nums,"numeric-"+kind,make)
if __name__=="__main__":main()
