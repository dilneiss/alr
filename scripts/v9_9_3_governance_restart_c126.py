"""Live empty-store restart, credential rotation and management isolation controls.

No activation, positive grant, production mutation or formal D10 credit.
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
from v9_9_3_governance_denial_c125 import BASELINE_MODES, CAPS, cases as prior_cases, evaluate as prior_evaluate

PERMISSIONS = {"reader": ["infer"], "promoter": ["infer", "promote"], "revoker": ["infer", "revoke"]}
SNAPSHOT = "fdd555555746f8e982514fb7e297edda8fed6f0f8cbcd852f063c6454e4ed912"
BINARY_SHA = "2bebb870e5ac0f2011e89c7e1b65ff3e22b5c8742a2b1ddd184105b0f764658b"


def wire(transport, operation, arguments):
    if transport == "rest":
        return f"/v1/artifacts/capabilities/{operation}", arguments
    return "/mcp", dict(jsonrpc="2.0", id=126, method="tools/call",
                         params=dict(name=f"alr.artifacts.capabilities.{operation}", arguments=arguments))


def cases(epoch):
    for c in prior_cases():
        if c["kind"] == "inference":
            yield {**c, "expected": "baseline", "headers": {}}
    for transport in ("rest", "mcp"):
        for operation, permitted in (("approve", "promoter"), ("revoke", "revoker")):
            for role in PERMISSIONS:
                args = dict(capability="score", domain="default", task_profile="default")
                if operation == "revoke":
                    args["reason"] = "isolated negative control"
                route, body = wire(transport, operation, args)
                expected = "no_active" if role == permitted else "permission"
                yield dict(id=f"{operation}/{role}/{transport}", kind="management", expected=expected,
                           permission="promote" if operation == "approve" else "revoke", operation=operation,
                           transport=transport, role=role, route=route, body=body, headers={})
        route, body = wire(transport, "status", dict(domain="default", task_profile="default"))
        for label, role, headers, expected in (
            ("missing", "missing", {}, 401), ("invalid", "invalid", {}, 401),
            ("foreign_tenant", "reader", {"x-alr-tenant": "foreign"}, 403),
            *(([("rotated_key", "old_reader", {}, 401)]) if epoch == 1 else []),
        ):
            yield dict(id=f"auth/{label}/{transport}", kind="auth", expected=expected, role=role,
                       transport=transport, route=route, body=body, headers=headers)
        # A claimed actor must never elevate the actual credential's privileges.
        route, body = wire(transport, "approve", dict(capability="score", domain="default", task_profile="default"))
        yield dict(id=f"spoof/{transport}", kind="management", expected="permission", permission="promote",
                   operation="approve", transport=transport, role="reader", route=route, body=body,
                   headers={"x-alr-actor": "promoter"})
        route, body = wire(transport, "status", dict(domain="default", task_profile="default"))
        yield dict(id=f"status/{transport}", kind="status", expected="empty", role="reader", transport=transport,
                   route=route, body=body, headers={})


def evaluate(case, status, response):
    if case["kind"] == "inference":
        if not prior_evaluate(case, status, response):
            return False
        value = response.get("result", {}) if case["transport"] == "mcp" else response
        state = value.get("capability_state", {})
        domain, profile, cap, _ = case["id"].split("/")
        return (value.get("authorization_reason") == "no_active_artifact" and state.get("reason") == "no_active_artifact"
                and state.get("authorized") is False and state.get("artifact_sha256") is None
                and state.get("active_generation") == 0 and state.get("domain") == domain
                and state.get("task_profile") == profile and state.get("capability") == cap)
    if case["kind"] == "auth":
        return status == case["expected"] and "result" not in response and "error" in response
    if case["kind"] == "management":
        error = response.get("error")
        if case["transport"] == "mcp":
            if status != 200 or not isinstance(error, dict) or error.get("code") != -32003 or "result" in response:
                return False
            message = error.get("message", "")
        else:
            if status != 403 or "grant" in response or response.get("revoked") is True:
                return False
            message = error if isinstance(error, str) else ""
        if case["expected"] == "permission":
            return case["permission"] in message and "permission" in message
        return ("artifact must be active" in message if case["operation"] == "approve" else "no active artifact" in message)
    value = response.get("result", {}) if case["transport"] == "mcp" else response
    return (status == 200 and value.get("governance_mode") == "strict" and value.get("active_generation") == 0
            and value.get("grants") == [] and value.get("evaluations") == [] and value.get("revocations") == []
            and set(value.get("capabilities", {})) == set(CAPS)
            and all(value["capabilities"][cap].get("authorized") is False for cap in CAPS))


def request(base, route, body=None, key=None, extra=None):
    headers = {"Accept": "application/json", **(extra or {})}
    if key is not None:
        headers["Authorization"] = "Bearer " + key
    raw = None if body is None else json.dumps(body).encode("utf8")
    if raw is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(base+route, data=raw, headers=headers, method="GET" if body is None else "POST")
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(req, timeout=10) as r:
            return r.status, json.loads(r.read().decode("utf8"))
    except urllib.error.HTTPError as r:
        return r.code, json.loads(r.read().decode("utf8"))


def run_epoch(binary, path, epoch, keys):
    principals = [dict(actor=role, tenant="c126", api_key=keys[role], permissions=permissions, automated=False)
                  for role, permissions in PERMISSIONS.items()]
    principals_path = path/"principals.json"
    principals_path.write_text(json.dumps(principals), encoding="utf8")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    env = {k: v for k,v in os.environ.items() if not k.upper().startswith("ALR_")}
    env.update(ALR_BIND_HOST="127.0.0.1", ALR_PORT=str(port), ALR_DATA_DIR=str(path/"data"),
               ALR_TENANT="c126", ALR_PRINCIPALS=str(principals_path), ALR_CAPABILITY_GOVERNANCE="strict")
    rows = []
    with (path/f"server-{epoch}.log").open("wb") as log:
        proc = subprocess.Popen([str(binary.resolve()), "serve"], cwd=path, env=env, stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic()+30
            while time.monotonic() < deadline:
                require(proc.poll() is None, "server exited before readiness")
                try:
                    status, body = request(base, "/ready")
                    if status == 200 and body.get("status") == "ready":
                        break
                except (OSError, ValueError):
                    pass
                time.sleep(.25)
            else:
                raise RuntimeError("server readiness timeout")
            for case in cases(epoch):
                status, body = request(base, case["route"], case["body"], keys.get(case["role"]), case["headers"])
                rows.append(dict(epoch=epoch, case=case, http_status=status, response=body, passed=evaluate(case,status,body)))
            require(proc.poll() is None, "server exited during controls")
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=10)
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--binary", type=Path, required=True)
    p.add_argument("--out", type=Path, required=True)
    a = p.parse_args()
    require(not a.out.exists(), "output exists")
    snapshot, binary = source_snapshot(), pin(ROOT, a.binary)
    require(snapshot == SNAPSHOT and binary["sha256"] == BINARY_SHA, "unexpected C125 build identity")
    with tempfile.TemporaryDirectory(prefix="c126-governance-") as tmp:
        path = Path(tmp)
        keys = {role: secrets.token_hex(32) for role in (*PERMISSIONS, "invalid")}
        rows = run_epoch(a.binary, path, 0, keys)
        require((path/"data").is_dir(), "missing persisted store")
        keys["old_reader"] = keys["reader"]
        keys["reader"] = secrets.token_hex(32)
        rows += run_epoch(a.binary, path, 1, keys)
    require(source_snapshot() == snapshot and pin(ROOT,a.binary) == binary, "producer changed")
    summary = dict(controls=len(rows), passed=sum(r["passed"] for r in rows), failed=sum(not r["passed"] for r in rows))
    report = dict(schema=1, development_only=True, formal_qualification=False, promotion_eligible=False,
                  source_snapshot_at_execution=snapshot, binary=binary, epochs=2, same_store=True, reader_key_rotated=True,
                  limitations=["Empty-store negative controls only", "Forced process restart, not graceful shutdown", "No positive capability lifecycle or D10 credit"], summary=summary, rows=rows)
    with a.out.open("x", encoding="utf8") as f:
        json.dump(report,f,indent=2,ensure_ascii=False,allow_nan=False)
        f.write("\n")
    print(json.dumps(summary))
    return int(summary["failed"] != 0)


if __name__ == "__main__":
    raise SystemExit(main())
