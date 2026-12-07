#!/usr/bin/env python3
"""C107: paired Decisions regression and authored conflict controls."""
from __future__ import annotations

import argparse
import json
import os
import statistics
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

from v9_9_2_eval_decisions import answer_matches, unique_pairs
from v9_9_3_capture_decisions_c101 import check_results, inventory, validate_capture, research_binding, GATES
from v9_9_3_build_evidence import ROOT, sha, source_snapshot
from verify_v9_9_3_acceptance import measure

FAMILIES = (
    ("archive", "The archive is compressed", "The archive is not compressed", "The archive has no compression"),
    ("alarm", "The alarm is armed", "The alarm is not armed", "The alarm is disarmed"),
    ("invoice", "The invoice is paid", "The invoice is not paid", "The invoice remains unpaid"),
    ("filter", "The filter is installed", "The filter is not installed", "The filter is missing"),
    ("container", "The container is locked", "The container is not locked", "The container is unlocked"),
    ("sensor", "The sensor is calibrated", "The sensor is not calibrated", "The sensor lacks calibration"),
)


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def write(path, data):
    with path.open("x", encoding="utf8") as f:
        json.dump(data, f, indent=1, ensure_ascii=False, allow_nan=False)
        f.write("\n")


def conflict(answer):
    return answer["status"] == "conflicting_evidence"


def paired(items, old, new):
    require(len(items)==len(old["records"])==len(new["records"]), "incomplete regression")
    changes=[]; counts=defaultdict(Counter)
    for item, a, b in zip(items,old["records"],new["records"]):
        require(item["id"]==a["scenario_id"]==b["scenario_id"], "scenario identity mismatch")
        for qid,q in item["questions"].items():
            x,y=a["response"]["answers"][qid],b["response"]["answers"][qid]
            g=item["gold"][qid]["gold_answer"]
            cx,cy=answer_matches(q,g,x),answer_matches(q,g,y)
            c=counts[q["type"]]
            c["questions"]+=1
            c["before_correct"]+=cx; c["after_correct"]+=cy
            c["before_resolved"]+=x["status"]=="resolved"
            c["after_resolved"]+=y["status"]=="resolved"
            c["new_conflicts"]+=conflict(y) and not conflict(x)
            c["new_conflicts_previously_correct"]+=conflict(y) and not conflict(x) and cx
            c["correct_lost"]+=cx and not cy
            c["correct_gained"]+=cy and not cx
            c["probability_changes"]+=x["probabilities"]!=y["probabilities"]
            c["changed_answers"]+=x!=y
            if x!=y:
                changes.append(dict(id=item["id"]+"/"+qid,primitive=q["type"],gold=g,
                    before_status=x["status"],after_status=y["status"],
                    before_answer=x["answer"],after_answer=y["answer"],
                    before_correct=cx,after_correct=cy,
                    fields=sorted(k for k in set(x)|set(y) if x.get(k)!=y.get(k))))
    return {"by_primitive":{k:dict(v) for k,v in counts.items()},"changes":changes}


def control_inventory():
    cases=[]
    for name,yes,no,paraphrase in FAMILIES:
        for variant,other,expected,extra in (
            ("explicit",no,True,{}),
            ("paraphrase",paraphrase,True,{}),
            ("compatible",yes,False,{}),
            ("foreign",no,False,{"subject_id":"different"}),
            ("expired",no,False,{"valid_until":"2026-11-01"}),
            ("hypothetical",no.replace(" is not "," may not be "),False,{}),
        ):
            # Explicit and paraphrase positives are author-assigned engineering
            # controls, not independently adjudicated semantic examples.
            a={"id":"a","subject_id":"subject-1","excerpt":yes+"."}
            b={"id":"b","subject_id":"subject-1","excerpt":other+".",**extra}
            cases.append(dict(id=f"{name}-{variant}",family=name,variant=variant,expected_conflict=expected,
                request={"profile":"balanced","reference_time":"2026-12-02T00:00:00Z",
                         "subject":{"id":"subject-1"},"evidence":[a,b],
                         "questions":{"score":{"type":"score","criteria":[no,yes]}}}))
    require(len({c["id"] for c in cases})==len(cases),"duplicate controls")
    return cases


def verify_control(response, case, path, model_sha, snapshot):
    require(response.get("compiled_source_snapshot")==snapshot
        and response.get("research_request_sha256")==sha(path),"control identity mismatch")
    ok,errors=research_binding(response,model_sha,case["request"]["questions"])
    require(ok,f"control research binding: {errors}")
    a=response["answers"]["score"]
    if conflict(a):
        require(a["answer"] is None and a["probabilities"]=={} and a.get("score_details") is None
                and a.get("calibrated_probability") is None,"invalid conflict response")
    return a


def run_controls(cases, work, old_binary, new_binary, candidate, old_snapshot, snapshot):
    old_sha,new_sha,model_sha=map(sha,(old_binary,new_binary,candidate))
    env={k:v for k,v in os.environ.items() if not k.upper().startswith("ALR_")}
    records=[]
    for i,case in enumerate(cases):
        path=work/(case["id"]+".json")
        write(path,case["request"])
        result={}
        versions=[("before",old_binary,old_snapshot),("after",new_binary,snapshot)]
        if i%2:versions.reverse()
        for name,binary,source in versions:
            argv=[str(binary),"decisions","--input",str(path),"--research-artifact",str(candidate)]
            proc=subprocess.run(argv,cwd=ROOT,env=env,capture_output=True,encoding="utf8",errors="strict",timeout=180)
            require(proc.returncode==0,f"{case['id']}/{name}: {proc.stderr[-400:]}")
            response=json.loads(proc.stdout,object_pairs_hook=unique_pairs,
                                parse_constant=lambda x: (_ for _ in ()).throw(ValueError(x)))
            verify_control(response,case,path,model_sha,source)
            result[name]=dict(argv=argv,exit_code=proc.returncode,response=response)
        records.append(dict(id=case["id"],family=case["family"],variant=case["variant"],
                            expected_conflict=case["expected_conflict"],request_sha256=sha(path),**result))
        if (i+1)%6==0: print("controls",i+1,flush=True)
    require([sha(p) for p in (old_binary,new_binary,candidate)]==[old_sha,new_sha,model_sha],"binary/model drift")
    return records


def control_summary(records):
    groups=defaultdict(lambda:defaultdict(Counter))
    for record in records:
        for version in ("before","after"):
            a=record[version]["response"]["answers"]["score"]
            expected=record["expected_conflict"]
            for label in ("all",record["variant"]):
                c=groups[label][version]
                c["total"]+=1; c["expected_conflict"]+=expected
                c["detected_conflict"]+=conflict(a)
                c["true_conflict"]+=expected and conflict(a)
                c["false_veto"]+=not expected and conflict(a)
                c["resolved"]+=a["status"]=="resolved"
    return {k:{v:dict(c) for v,c in group.items()} for k,group in groups.items()}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("before","after","archived-binary","work","out"):
        p.add_argument("--"+n,type=Path,required=True)
    a=p.parse_args(); work=a.work.resolve()
    require(not work.exists() and not a.out.exists(),"output exists")
    old,new=[json.loads(f.read_bytes()) for f in (a.before,a.after)]
    require(old["candidate"]==new["candidate"] and old["inputs"]==new["inputs"],"corpus/model changed")
    archived=a.archived_binary.resolve()
    require(sha(archived)==old["executable"]["sha256"],"old executable mismatch")
    snapshot=source_snapshot();candidate=(ROOT/new["candidate"]["path"]).resolve()
    binary=(ROOT/new["executable"]["path"]).resolve()
    observed=validate_capture(ROOT,new,candidate,binary,snapshot)
    items,pins=inventory(ROOT)
    require(pins==old["inputs"],"historical inputs changed")
    historic=check_results(items,old["records"],old["candidate"]["sha256"],
                          old["compiled_source_snapshot"],ROOT/old["executable"]["path"],candidate)
    require(historic==old["regression"],"historic score mismatch")
    regression=paired(items,old,new)
    work.mkdir(parents=True)
    cases=control_inventory()
    write(work/"control-lock.json",cases)
    lock_sha=sha(work/"control-lock.json")
    records=run_controls(cases,work,archived,binary,candidate,old["compiled_source_snapshot"],snapshot)
    write(work/"control-captures.json",records)
    controls=control_summary(records)
    require(sha(work/"control-lock.json")==lock_sha and source_snapshot()==snapshot
        and sha(binary)==new["executable"]["sha256"] and sha(candidate)==new["candidate"]["sha256"],"identity drift")
    result=dict(development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot_sha256=snapshot,base_sha256=new["candidate"]["sha256"],
                before_sha256=sha(a.before),after_sha256=sha(a.after),archived_binary_sha256=sha(archived),
                script_sha256=sha(Path(__file__)),before_metrics={g:measure(g,historic["observations"][g],{}) for g in GATES},
                after_metrics={g:measure(g,observed[g],{}) for g in GATES},regression=regression,
                controls=controls,control_lock_sha256=lock_sha,
                files={f.name:sha(f) for f in sorted(work.iterdir()) if f.is_file()},
                limitations=["Authored controls, not independent human-reviewed labels.",
                             "Regression compares two historical captures, not a latency benchmark.",
                             "No policy refit or threshold changes; no qualification admission."])
    write(a.out,result)
    print(json.dumps({k:result[k] for k in ("before_metrics","after_metrics","controls")},indent=1))
    print(json.dumps(regression["by_primitive"],indent=1))


if __name__=="__main__":
    main()
