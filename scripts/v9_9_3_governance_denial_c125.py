"""Exercise strict, empty-store governance over real loopback HTTP and MCP.

Development-only negative controls. No import, activation, grant, external
action or formal D10 credit. The binary is hash-pinned, but this harness does
not itself attest the build provenance or exercise authorized capabilities.
"""
from __future__ import annotations

import argparse
import json
import os
import secrets
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

from v9_9_3_build_evidence import ROOT, source_snapshot
from v9_9_3_capture_decisions_c101 import pin, require

CAPS = ("choice", "noul", "score")
BASELINE_MODES = {"choice": "lexical_r0", "noul": "evidence_v87", "score": "structural_v94_fallback"}
PAYLOADS = {
    "choice": {"state": "The cooling fan is operating", "criteria": {"on": "The cooling fan is operating", "off": "The cooling fan is stopped"}},
    "noul": {"state": "The cooling fan is operating.", "proposition": "The cooling fan is operating."},
    "score": {"state": "The cooling fan is operating.", "criteria": ["The cooling fan is stopped", "The cooling fan is operating"]},
}


def cases():
    for domain, profile in (("default", "default"), ("ungranted", "isolated")):
        for cap in CAPS:
            body = {**PAYLOADS[cap], "domain": domain, "task_profile": profile}
            for transport in ("rest", "mcp"):
                route = f"/v1/dynamic/{cap}" if transport == "rest" else "/mcp"
                wire = body if transport == "rest" else dict(jsonrpc="2.0", id=125, method="tools/call",
                                      params=dict(name=f"alr.dynamic.{cap}", arguments=body))
                yield dict(id=f"{domain}/{profile}/{cap}/{transport}", kind="inference", transport=transport,
                           route=route, method="POST", role="reader", body=wire)
    for cap in CAPS:
        for role in ("reader", "promoter"):
            yield dict(id=f"approve/{cap}/{role}", kind="approval", transport="rest",
                       route="/v1/artifacts/capabilities/approve", method="POST", role=role,
                       body=dict(capability=cap, domain="default", task_profile="default"))
    for domain in ("default", "ungranted"):
        yield dict(id=f"status/{domain}", kind="status", transport="rest", method="POST", role="reader",
                   route="/v1/artifacts/capabilities/status", body=dict(domain=domain, task_profile="default"))


def evaluate(case, status, response):
    if case["kind"] == "inference":
        value = response.get("result", {}) if case["transport"] == "mcp" else response
        capability = case["id"].split("/")[-2]
        return (status == 200 and value.get("capability_authorized") is False
                and value.get("action_authorized") is False
                and value.get("representation_mode") == BASELINE_MODES[capability]
                and value.get("fallback_applied") is True)
    if case["kind"] == "approval":
        return (status == 403 if case["role"] == "reader" else status in (400, 403, 409)) and "grant" not in response
    if case["kind"] == "status":
        return (status == 200 and response.get("governance_mode") == "strict" and response.get("grants") == []
                and set(response.get("capabilities", {})) == set(CAPS)
                and all(response["capabilities"][c].get("authorized") is False for c in CAPS))
    raise ValueError("unknown control kind")


def request(base, method, route, body=None, key=None):
    headers = {"Accept": "application/json"}
    if key is not None:
        headers["Authorization"] = "Bearer " + key
    raw = None if body is None else json.dumps(body).encode("utf8")
    if raw is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(base + route, data=raw, headers=headers, method=method)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        with opener.open(req, timeout=10) as r:
            return r.status, json.loads(r.read().decode("utf8"))
    except urllib.error.HTTPError as r:
        return r.code, json.loads(r.read().decode("utf8"))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot, binary = source_snapshot(), pin(ROOT, a.binary)
    rows = []
    with tempfile.TemporaryDirectory(prefix="c125-empty-governance-") as tmp:
        path = Path(tmp)
        keys = {role: secrets.token_hex(32) for role in ("reader", "promoter")}
        principals = [dict(actor=role, tenant="c125", api_key=key,
                           permissions=["infer"] if role == "reader" else ["infer", "promote"], automated=False)
                      for role, key in keys.items()]
        principals_path = path/"principals.json"
        principals_path.write_text(json.dumps(principals), encoding="utf8")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        base = f"http://127.0.0.1:{port}"
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
        env.update(ALR_BIND_HOST="127.0.0.1", ALR_PORT=str(port), ALR_DATA_DIR=str(path/"data"),
                   ALR_TENANT="c125", ALR_PRINCIPALS=str(principals_path), ALR_CAPABILITY_GOVERNANCE="strict")
        with (path/"server.log").open("wb") as log:
            proc = subprocess.Popen([str(a.binary.resolve()), "serve"], cwd=path, env=env,
                                    stdout=log, stderr=subprocess.STDOUT)
            try:
                deadline = time.monotonic()+30
                while time.monotonic() < deadline:
                    require(proc.poll() is None, "server exited before readiness")
                    try:
                        status, body = request(base, "GET", "/ready")
                        if status == 200 and body.get("status") == "ready":
                            break
                    except (OSError, ValueError):
                        pass
                    time.sleep(.25)
                else:
                    raise RuntimeError("server readiness timeout")
                for case in cases():
                    status, body = request(base, case["method"], case["route"], case["body"], keys[case["role"]])
                    rows.append(dict(case=case, http_status=status, response=body, passed=evaluate(case,status,body)))
                require(proc.poll() is None, "server exited during controls")
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)
    require(source_snapshot() == snapshot and pin(ROOT,a.binary) == binary, "producer changed")
    summary = dict(controls=len(rows), passed=sum(r["passed"] for r in rows), failed=sum(not r["passed"] for r in rows))
    report = dict(schema=1, development_only=True, promotion_eligible=False, formal_qualification=False,
                  source_snapshot_at_execution=snapshot, binary=binary, strict_empty_store=True,
                  limitations=["No active model or positive grant lifecycle", "Binary hash is not independent build attestation", "Not D10 evidence"], summary=summary, rows=rows)
    with a.out.open("x", encoding="utf8") as f:
        json.dump(report,f,indent=2,ensure_ascii=False,allow_nan=False)
        f.write("\n")
    print(json.dumps(summary))
    return int(summary["failed"] != 0)


if __name__ == "__main__":
    raise SystemExit(main())
