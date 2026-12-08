"""C162: live isolated synthetic capability lifecycle over REST and MCP.

The fixture and permissive policies come from the existing V9.5 regression
test. They are NOT production thresholds, scientific candidates or D10 credit.
"""
from __future__ import annotations
import argparse
import json
import os
import secrets
import shutil
import socket
import subprocess
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from v9_9_3_governance_restart_c126 import request,wire
from v9_9_3_governance_denial_c125 import CAPS,BASELINE_MODES
from v9_9_3_build_evidence import ROOT,sha,source_snapshot
from v9_9_3_contextual_anchors_c134 import require,write

SNAPSHOT="39110626f7bbd8a7f4996365912ffdbea6fcf9194fc0beec2ffcc654636e39c2"
BINARY="2bebb870e5ac0f2011e89c7e1b65ff3e22b5c8742a2b1ddd184105b0f764658b"
FIXTURE="8f073e21dc964fcde945d9f0e428c71383236727d8ae62abd4de65ad875243f7"
TEST_BINARY="cc9326ca4199d87981568251b32742d1584ae83ecc4716c870862ca30be99bde"
DATASETS={
    "artifact_eval.jsonl":("fixture","fc1e259e117388fa0b8a18765ac309757cf567955e7fa5473673359c47d032a7"),
    "choice_eval.jsonl":("cap_choice_eval","8827040337f5977ae320d37288f81aa55a4051105d51f6088f26f4c0b3424621"),
    "noul_eval.jsonl":("cap_noul_eval","13eb66dff4ecd7fd6f8aed14d1ba09e6b150dcf0d91cdf292d2f78e4ec862849"),
    "score_eval.jsonl":("cap_score_eval","4f376826c4e03af29ba507001c4d2a4d3b0d1d4b869f94741ea7002247be6478"),
    "score_sts_eval.jsonl":("cap_score_sts_eval","ad3fa8678b89829fbc37d4f6bd2d7a1d1f43dc4fc6fc48303909b79fca84de10"),
}
PERMISSIONS={"importer":["infer","admin","propose"],"validator":["infer","validate"],"promoter":["infer","promote"],"revoker":["infer","revoke"],"reader":["infer"]}
POLICIES={
    "choice":dict(min_accuracy=.50,max_far=.50,max_ece=.35,fallback_policy="fallback_to_baseline"),
    "noul":dict(min_accuracy=.50,max_far=.50,max_ece=.65,fallback_policy="fallback_to_baseline"),
    "score":dict(min_accuracy=.40,max_far=.30,min_exact_agreement=.40,max_mae=.60,max_ece=.65,min_ood_abstention=.40,allowed_task_profiles=["default","sts_pair"],fallback_policy="fallback_to_baseline"),
}
PAYLOADS={
    "choice":dict(state="customer charged twice duplicate debit on credit card",criteria={"dup_charge":"customer charged twice duplicate debit on credit card","cancel_wire":"cancel outgoing wire bank transfer immediately","login_fail":"cannot log into portal account locked"}),
    "noul":dict(state="The payment settled.",proposition="The payment settled."),
    "score":dict(state="Severe fund loss and customer data breach detected.",criteria={"rubric_id":"incident_sev_v95","direction":"ascending","min":0.,"max":4.,"levels":["compliant: normal operation with zero impact","watch: minor ui glitch quickly resolved","deviation: delayed processing affecting orders","outage: major service block halting checkout","critical: severe fund loss or customer data breach"]}),
}


def value(transport,response):
    return response.get("result",{}) if transport=="mcp" else response


def authorized(transport,status,response,cap,expected):
    v=value(transport,response);state=v.get("capability_state",{})
    semantic_mode="semantic_alrka1_v94" if cap=="score" else "semantic_alrka1"
    return (status==200 and v.get("capability_authorized") is expected and v.get("action_authorized") is False
            and state.get("authorized") is expected and state.get("capability")==cap
            and (v.get("representation_mode")==semantic_mode if expected else v.get("representation_mode")==BASELINE_MODES[cap])
            and (not expected or (state.get("artifact_sha256")==FIXTURE and state.get("active_generation",0)>0
                                  and state.get("approved") is True and state.get("passed_policy") is True
                                  and v.get("fallback_applied") is False)))


@contextmanager
def server(binary,path,keys,evaluator,authority,epoch):
    principals=[dict(actor=r,tenant="c162",api_key=keys[r],permissions=p,automated=False) for r,p in PERMISSIONS.items()]
    principal_path=path/"principals.json";principal_path.write_text(json.dumps(principals),encoding="utf8")
    datasets=[dict(dataset_id=ident,path=str(path/"eval"/name),sha256=h,split="operational_eval") for name,(ident,h) in DATASETS.items()]
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0));port=sock.getsockname()[1]
    base=f"http://127.0.0.1:{port}"
    env={k:v for k,v in os.environ.items() if not k.upper().startswith("ALR_")}
    env.update(ALR_BIND_HOST="127.0.0.1",ALR_PORT=str(port),ALR_DATA_DIR=str(path/"data"),ALR_TENANT="c162",
               ALR_PRINCIPALS=str(principal_path),ALR_CAPABILITY_GOVERNANCE="strict",ALR_ARTIFACT_PROFILE="open_world",
               ALR_CALIBRATION="off",ALR_EVIDENCE_MODE="reevaluate",ALR_EVALUATION_DATASETS=json.dumps(datasets),
               ALR_EVALUATORS=json.dumps([dict(evaluator_id="eval-svc-1",revision="rev-1",key=evaluator)]),
               ALR_CAPABILITY_POLICIES=json.dumps(POLICIES),ALR_REVOCATION_AUTHORITY_DIR=str(path/"authority"),
               ALR_REVOCATION_REQUIRE_AUTHORITY="true",ALR_REVOCATION_AUTHORITY_ID="c162-authority",ALR_REVOCATION_HMAC_KEY=authority)
    with (path/f"server-{epoch}.log").open("wb") as log:
        proc=subprocess.Popen([str(binary),"serve"],cwd=path,env=env,stdout=log,stderr=subprocess.STDOUT)
        try:
            deadline=time.monotonic()+30
            while time.monotonic()<deadline:
                if proc.poll() is not None:
                    log.flush()
                    detail=(path/f"server-{epoch}.log").read_text(encoding="utf8",errors="replace")
                    for secret in [*keys.values(),evaluator,authority]:detail=detail.replace(secret,"[redacted]")
                    raise RuntimeError("server exited before readiness: "+detail.replace(str(path),"[isolated-store]"))
                try:
                    status,body=request(base,"/ready")
                    if status==200 and body.get("status")=="ready":break
                except (OSError,ValueError):pass
                time.sleep(.25)
            else:raise RuntimeError("readiness timeout")
            yield base
        finally:
            proc.terminate()
            try:proc.wait(timeout=10)
            except subprocess.TimeoutExpired:proc.kill();proc.wait(timeout=10)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--fixture",type=Path,required=True)
    p.add_argument("--out",type=Path,required=True)
    a=p.parse_args();require(not a.out.exists(),"output exists")
    binary=(ROOT/"target/c162-producer/alr-serve.exe").resolve()
    test=ROOT/"target/debug/deps/v9_5_capability_governance_tests-c377d317c2027784.exe"
    artifact=a.fixture/"live/artifacts/inbox/abs-art.alrka"
    require(source_snapshot()==SNAPSHOT and sha(binary)==BINARY and sha(test)==TEST_BINARY and sha(artifact)==FIXTURE,"producer/fixture drift")
    for n,(_,h) in DATASETS.items():require(sha(a.fixture/"eval"/n)==h,"dataset drift")
    rows=[];keys={r:secrets.token_hex(32) for r in PERMISSIONS};evaluator=secrets.token_hex(32);authority=secrets.token_hex(32)
    with tempfile.TemporaryDirectory(prefix="c162-governance-") as temp:
        path=Path(temp);(path/"eval").mkdir();(path/"authority").mkdir()
        inbox=path/"data/artifacts/inbox";inbox.mkdir(parents=True)
        shutil.copyfile(artifact,inbox/"fixture.alrka")
        for n in DATASETS:shutil.copyfile(a.fixture/"eval"/n,path/"eval"/n)
        def call(base,epoch,ident,route,body,role,check,extra=None):
            status,response=request(base,route,body,keys[role],extra)
            passed=bool(check(status,response))
            # Redact secrets and local temporary paths in evidence, not semantic fields.
            encoded=json.dumps(response,ensure_ascii=False)
            for secret in [*keys.values(),evaluator,authority]:encoded=encoded.replace(secret,"[redacted]")
            encoded=encoded.replace(json.dumps(str(path))[1:-1],"[isolated-store]")
            rows.append(dict(epoch=epoch,id=ident,role=role,route=route,request=body,status=status,response=json.loads(encoded),passed=passed))
            print(ident,status,passed,flush=True)
            return passed
        def infer(base,epoch,stage,cap,expected,domain="default",profile="default"):
            for tr in ("rest","mcp"):
                body={**PAYLOADS[cap],"domain":domain,"task_profile":profile}
                route=f"/v1/dynamic/{cap}" if tr=="rest" else "/mcp"
                if tr=="mcp":body=dict(jsonrpc="2.0",id=162,method="tools/call",params=dict(name=f"alr.dynamic.{cap}",arguments=body))
                call(base,epoch,f"{stage}/{cap}/{tr}/{domain}/{profile}",route,body,"reader",lambda st,r:authorized(tr,st,r,cap,expected))
        def manage(base,epoch,operation,cap,role,transport,expected,domain="default",profile="default"):
            args=dict(artifact_sha256=FIXTURE,capability=cap,domain=domain,task_profile=profile)
            if operation=="validate":args.update(tenant="c162",dataset_id=f"cap_{cap}_eval",split="operational_eval",evaluator_id="eval-svc-1",evaluator_revision="rev-1")
            if operation=="revoke":args["reason"]="isolated synthetic lifecycle test"
            route,body=wire(transport,operation,args)
            def check(st,r):
                v=value(transport,r)
                if not expected:return (st==403 if transport=="rest" else st==200 and "error" in r and "result" not in r)
                if st!=200 or "error" in r:return False
                if operation=="validate":return v.get("evaluated") is True and v.get("passed_policy") is True and v.get("authorized") is False
                if operation=="approve":return v.get("capability_state",{}).get("authorized") is True
                return True
            return call(base,epoch,f"{operation}/{cap}/{role}/{transport}",route,body,role,check)
        with server(binary,path,keys,evaluator,authority,0) as base:
            for cap in CAPS:infer(base,0,"empty",cap,False)
            for operation,role,body in (
                ("import","importer",dict(path="fixture.alrka",artifact_id="c162-fixture")),
                ("validate","validator",dict(artifact_id="c162-fixture",evidence=dict(artifact_sha256=FIXTURE,dataset_id="fixture",split="operational_eval",evaluator_id="eval-svc-1",evaluator_revision="rev-1",counts=dict(tp_or_known=80,fp=0,fn=0,oos_total=40,oos_accepted=0),metrics=dict(accuracy=1.,far=0.,ece=.02,brier=.04),signature_hex=""))),
                ("promote","promoter",dict(artifact_id="c162-fixture")),
            ):
                ok=call(base,0,"artifact/"+operation,f"/v1/artifacts/{operation}",body,role,lambda st,r:st==200 and "error" not in r)
                if not ok:break
            else:
                for cap in CAPS:infer(base,0,"ungranted",cap,False)
                for cap,tr in (("choice","rest"),("noul","mcp"),("score","rest")):
                    manage(base,0,"approve",cap,"reader",tr,False)
                    manage(base,0,"validate",cap,"validator",tr,True)
                    infer(base,0,"validated-not-approved",cap,False)
                    manage(base,0,"approve",cap,"promoter",tr,True)
                    infer(base,0,"approved",cap,True)
                for cap in CAPS:infer(base,0,"scope-denied",cap,False,"other")
                manage(base,0,"revoke","choice","revoker","mcp",True)
                for cap in CAPS:infer(base,0,"after-revoke",cap,cap!="choice")
        # No new store or reconstructed registry on restart.
        with server(binary,path,keys,evaluator,authority,1) as base:
            for cap in CAPS:infer(base,1,"restart",cap,cap!="choice")
            for tr in ("rest","mcp"):
                route,body=wire(tr,"status",dict(domain="default",task_profile="default"))
                call(base,1,"status/"+tr,route,body,"reader",lambda st,r:st==200 and value(tr,r).get("governance_mode")=="strict" and value(tr,r).get("active_generation",0)>0)
        for n,(_,h) in DATASETS.items():require(sha(path/"eval"/n)==h,"dataset mutated")
    require(source_snapshot()==SNAPSHOT and sha(binary)==BINARY and sha(artifact)==FIXTURE,"producer changed")
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,
                source_snapshot=SNAPSHOT,binary_sha256=BINARY,fixture_sha256=FIXTURE,fixture_test_binary_sha256=TEST_BINARY,
                dataset_sha256={n:h for n,(_,h) in DATASETS.items()},policies=POLICIES,fixture_only=True,
                summary=dict(controls=len(rows),passed=sum(r["passed"] for r in rows),failed=sum(not r["passed"] for r in rows)),rows=rows,
                limitations=["Existing synthetic regression fixture with permissive fixture-only thresholds; not a scientific candidate or D10 evidence.",
                             "Actual loopback REST/MCP; forced process restart; no external action authorization.",
                             "Legacy artifact validation request includes fixture claims; server is configured to reevaluate the pinned dataset."])
    write(a.out,report);print(report["summary"],flush=True)
    return int(report["summary"]["failed"]!=0)


if __name__=="__main__":raise SystemExit(main())
