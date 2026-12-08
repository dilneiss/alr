"""C163: live positive-store drift and tamper controls (synthetic only)."""
from __future__ import annotations
import argparse
import copy
import json
import os
import secrets
import shutil
import socket
import subprocess
import tempfile
import time
from pathlib import Path
from contextlib import contextmanager
from v9_9_3_positive_governance_c162 import (ROOT, SNAPSHOT, BINARY, TEST_BINARY, DATASETS, PERMISSIONS, POLICIES, PAYLOADS, BASELINE_MODES, CAPS, request, wire, value, sha, source_snapshot, require, write)

FIXTURES={"multi-cap":"29a535ae6dc331f603b7eed2e4f74e876d0d37c881d6c0e81c1998df18674589",
          "multi-cap-v2":"fc8baef7c5a89ee2da9dca93d86cad95467b5d9072dc540bf698a81613b78885"}
PRIOR="b3154ec25118772535a5c34782ba656a6cee18f40317e98387c842bc63fb34a7"
HARNESS="286a2fce8c00a6999838ae00b6a8595a2fe7f6cbaccceef196641125f082399a"

@contextmanager
def server(binary,path,keys,evaluator,authority,epoch,policies,quarantined=False):
    principals=[dict(actor=r,tenant="c163",api_key=keys[r],permissions=p,automated=False) for r,p in PERMISSIONS.items()]
    pp=path/"principals.json";pp.write_text(json.dumps(principals),encoding="utf8")
    datasets=[dict(dataset_id=i,path=str(path/"eval"/n),sha256=h,split="operational_eval") for n,(i,h) in DATASETS.items()]
    with socket.socket() as s:s.bind(("127.0.0.1",0));port=s.getsockname()[1]
    base=f"http://127.0.0.1:{port}"
    env={k:v for k,v in os.environ.items() if not k.upper().startswith("ALR_")}
    env.update(ALR_BIND_HOST="127.0.0.1",ALR_PORT=str(port),ALR_DATA_DIR=str(path/"data"),ALR_TENANT="c163",
               ALR_PRINCIPALS=str(pp),ALR_CAPABILITY_GOVERNANCE="strict",ALR_ARTIFACT_PROFILE="open_world",
               ALR_CALIBRATION="off",ALR_EVIDENCE_MODE="reevaluate",ALR_EVALUATION_DATASETS=json.dumps(datasets),
               ALR_EVALUATORS=json.dumps([dict(evaluator_id="eval-svc-1",revision="rev-1",key=evaluator)]),
               ALR_CAPABILITY_POLICIES=json.dumps(policies),ALR_REVOCATION_AUTHORITY_DIR=str(path/"authority"),
               ALR_REVOCATION_REQUIRE_AUTHORITY="true",ALR_REVOCATION_AUTHORITY_ID="c163-authority",ALR_REVOCATION_HMAC_KEY=authority)
    with (path/f"server-{epoch}.log").open("wb") as log:
        proc=subprocess.Popen([str(binary),"serve"],cwd=path,env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            deadline=time.monotonic()+30
            while time.monotonic()<deadline:
                require(proc.poll() is None,"server exited before readiness")
                try:
                    st,r=request(base,"/ready")
                    if (st,r.get("status"))==((503,"quarantined") if quarantined else (200,"ready")):break
                except (OSError,ValueError):pass
                time.sleep(.25)
            else:raise RuntimeError("readiness timeout")
            yield base
        finally:
            proc.terminate()
            try:proc.wait(timeout=10)
            except subprocess.TimeoutExpired:proc.kill();proc.wait(timeout=10)

def check_infer(tr,st,r,cap,expected,artifact,generation,reason=None):
    v=value(tr,r);state=v.get("capability_state",{})
    mode="semantic_alrka1_v94" if cap=="score" else "semantic_alrka1"
    return (st==200 and v.get("action_authorized") is False and v.get("capability_authorized") is expected
            and state.get("authorized") is expected and state.get("capability")==cap
            and state.get("artifact_sha256")==artifact and state.get("active_generation")==generation
            and v.get("representation_mode")== (mode if expected else BASELINE_MODES[cap])
            and (not expected or (state.get("approved") is True and state.get("passed_policy") is True and v.get("fallback_applied") is False))
            and (reason is None or reason in v.get("authorization_reason","")))

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixture",type=Path,required=True);p.add_argument("--out",type=Path,required=True)
    a=p.parse_args();require(not a.out.exists(),"output exists")
    binary=(ROOT/"target/c162-producer/alr-serve.exe").resolve()
    test=ROOT/"target/debug/deps/v9_5_capability_governance_tests-c377d317c2027784.exe"
    pins={binary:BINARY,test:TEST_BINARY,ROOT/"target/c162-positive-governance-corrected.json":PRIOR,
          ROOT/"scripts/v9_9_3_positive_governance_c162.py":HARNESS}
    for n,h in FIXTURES.items():pins[a.fixture/"live/artifacts/inbox"/(n+".alrka")]=h
    for n,(_,h) in DATASETS.items():pins[a.fixture/"eval"/n]=h
    require(source_snapshot()==SNAPSHOT and all(sha(p)==h for p,h in pins.items()),"input drift")
    keys={r:secrets.token_hex(32) for r in PERMISSIONS};evaluator=secrets.token_hex(32);authority=secrets.token_hex(32)
    rows=[];changes={}
    with tempfile.TemporaryDirectory(prefix="c163-governance-") as temp:
        path=Path(temp);(path/"eval").mkdir();(path/"authority").mkdir()
        inbox=path/"data/artifacts/inbox";inbox.mkdir(parents=True)
        for n in FIXTURES:shutil.copyfile(a.fixture/"live/artifacts/inbox"/(n+".alrka"),inbox/(n+".alrka"))
        for n in DATASETS:shutil.copyfile(a.fixture/"eval"/n,path/"eval"/n)
        def call(base,epoch,ident,route,body,role,check):
            st,r=request(base,route,body,keys.get(role))
            passed=bool(check(st,r))
            encoded=json.dumps(r,ensure_ascii=False)
            for secret in [*keys.values(),evaluator,authority]:encoded=encoded.replace(secret,"[redacted]")
            encoded=encoded.replace(json.dumps(str(path))[1:-1],"[isolated-store]")
            rows.append(dict(epoch=epoch,id=ident,role=role,route=route,request=body,status=st,response=json.loads(encoded),passed=passed))
            print(ident,st,passed,flush=True)
            return passed
        def activate(base,epoch,name):
            h=FIXTURES[name]
            for op,role,body in (
                ("import","importer",dict(path=name+".alrka",artifact_id=name)),
                ("validate","validator",dict(artifact_id=name,evidence=dict(artifact_sha256=h,dataset_id="fixture",split="operational_eval",evaluator_id="eval-svc-1",evaluator_revision="rev-1",counts=dict(tp_or_known=80,fp=0,fn=0,oos_total=40,oos_accepted=0),metrics=dict(accuracy=1.,far=0.,ece=.02,brier=.04),signature_hex=""))),
                ("promote","promoter",dict(artifact_id=name))):
                require(call(base,epoch,name+"/"+op,f"/v1/artifacts/{op}",body,role,lambda st,r:st==200 and "error" not in r),"fixture activation failed")
        def grant(base,epoch,name,cap):
            h=FIXTURES[name]
            for op,role in (("validate","validator"),("approve","promoter")):
                args=dict(artifact_sha256=h,capability=cap,domain="default",task_profile="default")
                if op=="validate":args.update(tenant="c163",dataset_id=f"cap_{cap}_eval",split="operational_eval",evaluator_id="eval-svc-1",evaluator_revision="rev-1")
                route,body=wire("rest",op,args)
                require(call(base,epoch,name+"/"+cap+"/"+op,route,body,role,lambda st,r:st==200 and (r.get("passed_policy") is True and r.get("authorized") is False if op=="validate" else r.get("capability_state",{}).get("authorized") is True)),"grant setup failed")
        def infer(base,epoch,stage,cap,expected,name,generation,reason=None):
            for tr in ("rest","mcp"):
                args={**PAYLOADS[cap],"domain":"default","task_profile":"default"}
                route=f"/v1/dynamic/{cap}" if tr=="rest" else "/mcp"
                body=args if tr=="rest" else dict(jsonrpc="2.0",id=163,method="tools/call",params=dict(name=f"alr.dynamic.{cap}",arguments=args))
                call(base,epoch,f"{stage}/{cap}/{tr}",route,body,"reader",lambda st,r:check_infer(tr,st,r,cap,expected,FIXTURES[name],generation,reason))
        name="multi-cap"
        with server(binary,path,keys,evaluator,authority,0,POLICIES) as base:
            activate(base,0,name)
            for cap in CAPS:grant(base,0,name,cap)
            for cap in CAPS:infer(base,0,"initial",cap,True,name,1)
            ds=path/"eval/score_eval.jsonl";original=ds.read_bytes()
            ds.write_bytes(original+b"\n")
            changes["dataset"]=dict(original=DATASETS[ds.name][1],mutated=sha(ds))
            for cap in CAPS:infer(base,0,"dataset-drift",cap,cap!="score",name,1,"digest mismatch" if cap=="score" else None)
            ds.write_bytes(original)
            for cap in CAPS:infer(base,0,"dataset-restored",cap,True,name,1)
        tight=copy.deepcopy(POLICIES);tight["noul"]["min_accuracy"]=.99
        changes["policy"]=dict(original=POLICIES["noul"],changed=tight["noul"])
        with server(binary,path,keys,evaluator,authority,1,tight) as base:
            for cap in CAPS:infer(base,1,"policy-drift",cap,cap!="noul",name,1,"policy digest changed" if cap=="noul" else None)
        with server(binary,path,keys,evaluator,authority,2,POLICIES) as base:
            for cap in CAPS:infer(base,2,"policy-restored",cap,True,name,1)
            name="multi-cap-v2";activate(base,2,name)
            for cap in CAPS:infer(base,2,"new-generation",cap,False,name,2,"not independently evaluated")
            for cap in CAPS:grant(base,2,name,cap)
            for cap in CAPS:infer(base,2,"new-grants",cap,True,name,2)
        registry=path/"data/artifacts/registry.json";old_hash=sha(registry);doc=json.loads(registry.read_text(encoding="utf8"))
        active=[g for g in doc["capability_grants"] if g["artifact_sha256"]==FIXTURES[name]]
        require(len(active)==3,"active grant inventory mismatch")
        active[0]["domain"]="forged_domain"
        registry.write_text(json.dumps(doc,indent=2),encoding="utf8")
        changes["registry"]=dict(original=old_hash,mutated=sha(registry),field="domain")
        with server(binary,path,keys,evaluator,authority,3,POLICIES,quarantined=True) as base:
            call(base,3,"quarantine/ready","/ready",None,None,lambda st,r:st==503 and r.get("status")=="quarantined" and r.get("knowledge_ready") is False)
            for cap in CAPS:
                for tr in ("rest","mcp"):
                    args=PAYLOADS[cap];route=f"/v1/dynamic/{cap}" if tr=="rest" else "/mcp"
                    body=args if tr=="rest" else dict(jsonrpc="2.0",id=163,method="tools/call",params=dict(name=f"alr.dynamic.{cap}",arguments=args))
                    call(base,3,f"quarantine/{cap}/{tr}",route,body,"reader",lambda st,r: (st==423 and "error" in r) if tr=="rest" else (st==200 and "error" in r and "result" not in r and "quarantin" in json.dumps(r["error"]).lower()))
        require(all(sha(path/"eval"/n)==h for n,(_,h) in DATASETS.items()),"fixture dataset changed")
    require(source_snapshot()==SNAPSHOT and all(sha(p)==h for p,h in pins.items()),"input changed")
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,source_snapshot=SNAPSHOT,
                inputs={str(p):h for p,h in pins.items()},changes=changes,rows=rows,
                summary=dict(controls=len(rows),passed=sum(r["passed"] for r in rows),failed=sum(not r["passed"] for r in rows)),
                limitations=["Synthetic fixture policies only; no D10 gate credit.","Cached pinned server; no new source attestation.","Signed replay tested by existing Rust regression only, not this live harness."])
    write(a.out,report);print(report["summary"],flush=True)
    return int(report["summary"]["failed"]!=0)
if __name__=="__main__":raise SystemExit(main())
