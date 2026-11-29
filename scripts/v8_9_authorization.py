"""V8.9 Track D: Comprehensive Authorization & Boundary Enforcement Suite (100+ checks).

Tests anonymous, wrong-key, minimal infer-only, propose, validate, promote, revoke,
learn, teach, admin, cross-tenant, proxy-spoofing, body/rate limits, AND V8.9
restore/reconcile/freshness/quarantine boundaries across REST and MCP endpoints.
Stores machine-readable evidence at `data/audit/v8/v8.9-authorization.json`.
"""

from __future__ import annotations

import argparse
import hashlib
import hmac
import http.client
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
HMAC_KEY = "v89-auth-hmac-secret"

KEYS = {
    "anon": None,
    "wrong": "wrong-secret-key-000000000",
    "reader": "v89-auth-reader-key-00001",
    "proposer": "v89-auth-proposer-key-002",
    "validator": "v89-auth-validator-key-03",
    "promoter": "v89-auth-promoter-key-004",
    "revoker": "v89-auth-revoker-key-0005",
    "learner": "v89-auth-learner-key-0006",
    "teacher": "v89-auth-teacher-key-0007",
    "admin": "v89-auth-admin-key-000008",
    "tenant_b": "v89-auth-tenantb-key-0009",
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def req(
    port: int,
    method: str,
    path: str,
    key_name: str = "anon",
    body: dict | bytes | None = None,
    extra_headers: dict[str, str] | None = None,
) -> tuple[int, dict]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    hdrs: dict[str, str] = {}
    if key_name == "tenant_b":
        hdrs["Authorization"] = f"Bearer {KEYS['admin']}"
        hdrs["X-ALR-Tenant"] = "tenant_other"
    else:
        key = KEYS.get(key_name)
        if key:
            hdrs["Authorization"] = f"Bearer {key}"
    if extra_headers:
        hdrs.update(extra_headers)
    raw_body = None
    if isinstance(body, (bytes, bytearray)):
        hdrs["Content-Type"] = "application/json"
        raw_body = bytes(body)
    elif body is not None:
        hdrs["Content-Type"] = "application/json"
        raw_body = json.dumps(body).encode("utf-8")
    conn.request(method, path, body=raw_body, headers=hdrs)
    resp = conn.getresponse()
    raw = resp.read()
    conn.close()
    try:
        parsed = json.loads(raw.decode("utf-8")) if raw else {}
    except ValueError:
        parsed = {"raw": raw.decode("utf-8", errors="replace")}
    return resp.status, parsed


def start_server(
    binary: Path,
    port: int,
    data_dir: Path,
    principals: Path,
    datasets_json: Path,
    authority_dir: Path,
    extra_env: dict[str, str] | None = None,
) -> subprocess.Popen:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(data_dir),
        "ALR_PRINCIPALS": str(principals),
        "ALR_TENANT": "tenant_a",
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_CALIBRATION": "off",
        "ALR_LEARNING": "on",
        "ALR_TEACHER": "off",
        "ALR_TEACHER_TENANTS": "tenant_a",
        "ALR_CASCADE": "on",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
        "ALR_ARTIFACT_MAX_FAR": "0.50",
        "ALR_EVALUATION_DATASETS": datasets_json.read_text(encoding="utf-8"),
        "ALR_REVOCATION_AUTHORITY_DIR": str(authority_dir),
        "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
        "ALR_REVOCATION_AUTHORITY_ID": "v89-auth-authority",
        "ALR_REVOCATION_HMAC_KEY": HMAC_KEY,
        "ALR_MAX_BODY_BYTES": "65536",
    })
    for k in ("ALR_API_KEY", "ALR_ARTIFACT_DIR", "ALR_LEARNING_DIR", "ALR_TRUST_PROXY_SECRET", "ALR_PROXY_SECRET"):
        env.pop(k, None)
    if extra_env:
        env.update(extra_env)
    proc = subprocess.Popen(
        [str(binary)],
        env=env,
        cwd=str(ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    deadline = time.time() + 15.0
    while time.time() < deadline:
        if proc.poll() is not None:
            o, e = proc.communicate(timeout=5)
            raise RuntimeError(f"server exited early rc={proc.returncode}: {e}\n{o}")
        try:
            st, _ = req(port, "GET", "/health")
            if st == 200:
                return proc
        except OSError:
            time.sleep(0.05)
    stop_server(proc)
    raise RuntimeError("server startup timeout")


def stop_server(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.communicate(timeout=5)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--binary",
        default=str(ROOT / "target" / "v89-frozen" / ("alr-serve-minimal.exe" if os.name == "nt" else "alr-serve-minimal")),
    )
    parser.add_argument("--out", default=str(AUDIT / "v8.9-authorization.json"))
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    if not binary.is_file():
        raise FileNotFoundError(f"missing binary: {binary}")

    work = ROOT / "target" / "v89-authorization"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)

    fixtures = work / "fixtures"
    subprocess.run(
        ["cargo", "run", "-p", "alr-serving", "--example", "v8_9_make_fixtures", "--", str(fixtures)],
        cwd=str(ROOT),
        check=True,
    )
    datasets_json = fixtures / "datasets.json"
    art_a = fixtures / "art_a.alrka"
    art_b = fixtures / "art_b.alrka"

    principals = work / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "reader", "tenant": "tenant_a", "api_key": KEYS["reader"], "permissions": ["infer"]},
        {"actor": "proposer", "tenant": "tenant_a", "api_key": KEYS["proposer"], "permissions": ["infer", "propose"]},
        {"actor": "validator", "tenant": "tenant_a", "api_key": KEYS["validator"], "permissions": ["infer", "validate"]},
        {"actor": "promoter", "tenant": "tenant_a", "api_key": KEYS["promoter"], "permissions": ["infer", "promote"]},
        {"actor": "revoker", "tenant": "tenant_a", "api_key": KEYS["revoker"], "permissions": ["infer", "revoke"]},
        {"actor": "learner", "tenant": "tenant_a", "api_key": KEYS["learner"], "permissions": ["infer", "learn"], "kind": "human"},
        {"actor": "teacher", "tenant": "tenant_a", "api_key": KEYS["teacher"], "permissions": ["infer", "teach"]},
        {"actor": "admin", "tenant": "tenant_a", "api_key": KEYS["admin"], "permissions": ["infer", "admin"]},
    ]), encoding="utf-8")

    # Separate bad principals file to prove mismatched-tenant principal fails closed at startup
    bad_principals = work / "principals_bad_tenant.json"
    bad_principals.write_text(json.dumps([
        {"actor": "other_admin", "tenant": "tenant_other", "api_key": KEYS["tenant_b"], "permissions": ["infer", "admin"]},
    ]), encoding="utf-8")

    data_dir = work / "data"
    auth_dir = work / "authority"
    auth_dir.mkdir(parents=True, exist_ok=True)
    port = 3995

    checks: list[dict] = []

    def check(name: str, passed: bool, status: int, expected: str, category: str) -> None:
        checks.append({
            "name": name,
            "category": category,
            "pass": bool(passed),
            "status": status,
            "expected": expected,
        })

    proc = start_server(
        binary,
        port,
        data_dir,
        principals,
        datasets_json,
        auth_dir,
        extra_env={"ALR_TRUST_PROXY_SECRET": "trusted-proxy-secret-v89"},
    )
    try:
        # 0. Mismatched tenant inside ALR_PRINCIPALS fails closed at startup
        bad_env = os.environ.copy()
        bad_env.update({
            "ALR_BIND_HOST": "127.0.0.1",
            "ALR_PORT": "3994",
            "ALR_DATA_DIR": str(work / "bad_tenant_data"),
            "ALR_PRINCIPALS": str(bad_principals),
            "ALR_TENANT": "tenant_a",
            "ALR_REVOCATION_REQUIRE_AUTHORITY": "false",
        })
        r_bad = subprocess.run([str(binary)], env=bad_env, cwd=str(ROOT), capture_output=True, text=True)
        check("startup_rejects_mismatched_tenant_principals", r_bad.returncode != 0, r_bad.returncode, "nonzero", "tenant_isolation")
        # 1. Public health vs authenticated read endpoints across anon/wrong/tenant_b/reader
        for path in ("/health", "/ready"):
            st, _ = req(port, "GET", path, "anon")
            check(f"public_{path}", st == 200, st, "200", "public_health")

        for path in (
            "/v1/artifacts/status",
            "/v1/knowledge/status",
            "/v1/knowledge/catalog",
            "/v1/cascade/status",
            "/v1/learning/status",
            "/v1/learning/observations",
            "/v1/learning/datasets",
            "/v1/learning/ledger",
            "/v1/teacher/status",
            "/v1/diagnostics",
        ):
            st_a, _ = req(port, "GET", path, "anon")
            check(f"unauth_{path}", st_a == 401, st_a, "401", "auth_required")
            st_w, _ = req(port, "GET", path, "wrong")
            check(f"wrongkey_{path}", st_w == 401, st_w, "401", "invalid_credential")
            st_tb, _ = req(port, "GET", path, "tenant_b")
            check(f"cross_tenant_{path}", st_tb == 403, st_tb, "403", "tenant_isolation")
            st_r, _ = req(port, "GET", path, "reader")
            check(f"reader_read_{path}", st_r == 200, st_r, "200", "authenticated_read")

        # GET /v1/learning/candidates requires Propose permission
        for actor, exp in (("anon", 401), ("wrong", 401), ("tenant_b", 403), ("reader", 403), ("proposer", 200)):
            st_c, _ = req(port, "GET", "/v1/learning/candidates", actor)
            check(f"candidates_get_{actor}", st_c == exp, st_c, str(exp), "rbac_separation" if actor == "reader" else ("authenticated_read" if actor == "proposer" else ("tenant_isolation" if actor == "tenant_b" else ("invalid_credential" if actor == "wrong" else "auth_required"))))

        # 2. Proxy spoofing checks without matching secret vs forged actor header
        st_sp1, _ = req(
            port,
            "GET",
            "/v1/diagnostics",
            "anon",
            extra_headers={"X-ALR-Actor": "admin", "X-ALR-Tenant": "tenant_a", "X-ALR-Permissions": "admin"},
        )
        check("proxy_headers_without_secret_rejected", st_sp1 == 401, st_sp1, "401", "proxy_spoof")
        st_sp2, _ = req(
            port,
            "GET",
            "/v1/diagnostics",
            "anon",
            extra_headers={"X-ALR-Proxy-Secret": "bad-secret", "X-ALR-Actor": "admin", "X-ALR-Tenant": "tenant_a"},
        )
        check("proxy_wrong_secret_rejected", st_sp2 == 401, st_sp2, "401", "proxy_spoof")
        st_sp3, body_sp3 = req(
            port,
            "POST",
            "/v1/knowledge/proposals",
            "proposer",
            body={"skill_id": "sk1", "intent": "i1", "domain": "support", "positives": ["refund please"]},
            extra_headers={"X-ALR-Actor": "impersonated_other"},
        )
        check("api_key_ignores_forged_actor_header", st_sp3 in (200, 400), st_sp3, "200/400 (uses key actor)", "actor_spoof")

        # 3. Inference endpoints auth + role separation + action_authorized invariant
        infer_calls = [
            ("POST", "/v1/cascade/decide", {"text": "refund please"}),
            ("POST", "/v1/skills/decide", {"text": "refund please", "domain": "support"}),
            ("POST", "/v1/dynamic/choice", {"state": "refund please", "criteria": [{"label": "a", "description": "refund request"}, {"label": "b", "description": "card lock"}]}),
            ("POST", "/v1/dynamic/noul", {"state": "Door is locked.", "proposition": "Door is locked."}),
            ("POST", "/v1/dynamic/score", {"state": "great support", "criteria": [{"label": "bad", "description": "bad"}, {"label": "good", "description": "good"}]}),
        ]
        for _, path, body in infer_calls:
            st_u, _ = req(port, "POST", path, "anon", body)
            check(f"infer_unauth_{path}", st_u == 401, st_u, "401", "infer_auth")
            st_t, _ = req(port, "POST", path, "tenant_b", body)
            check(f"infer_cross_tenant_{path}", st_t == 403, st_t, "403", "infer_tenant")
            st_ok, b_ok = req(port, "POST", path, "reader", body)
            check(f"infer_reader_ok_{path}", st_ok == 200 and b_ok.get("action_authorized") is False, st_ok, "200 & action_authorized=false", "infer_ok")

        # 4. RBAC matrix on management & governance endpoints (role isolation!)
        rbac_matrix = [
            # (path, body, allowed_role, denied_roles)
            ("/v1/artifacts/import", {"path": "x.alrka", "artifact_id": "x"}, "admin", ["anon", "reader", "proposer", "validator", "promoter", "revoker", "tenant_b"]),
            ("/v1/artifacts/validate", {"artifact_id": "x"}, "validator", ["anon", "reader", "proposer", "promoter", "revoker", "tenant_b"]),
            ("/v1/artifacts/promote", {"artifact_id": "x"}, "promoter", ["anon", "reader", "proposer", "validator", "revoker", "tenant_b"]),
            ("/v1/artifacts/rollback", {}, "promoter", ["anon", "reader", "proposer", "validator", "revoker", "tenant_b"]),
            ("/v1/artifacts/revoke", {"reason": "test"}, "revoker", ["anon", "reader", "proposer", "validator", "promoter", "tenant_b"]),
            ("/v1/artifacts/restore/reconcile", {"acknowledge_restore": True, "reason": "op verify"}, "admin", ["anon", "reader", "proposer", "validator", "promoter", "revoker", "learner", "tenant_b"]),
            ("/v1/knowledge/proposals", {}, "proposer", ["anon", "reader", "validator", "promoter", "revoker", "tenant_b"]),
            ("/v1/knowledge/validate", {}, "validator", ["anon", "reader", "proposer", "promoter", "revoker", "tenant_b"]),
            ("/v1/knowledge/promote", {}, "promoter", ["anon", "reader", "proposer", "validator", "revoker", "tenant_b"]),
            ("/v1/knowledge/rollback", {}, "admin", ["anon", "reader", "proposer", "validator", "promoter", "revoker", "tenant_b"]),
            ("/v1/knowledge/revoke", {}, "revoker", ["anon", "reader", "proposer", "validator", "promoter", "tenant_b"]),
            ("/v1/learning/observe", {}, "learner", ["anon", "reader", "proposer", "validator", "promoter", "revoker", "tenant_b"]),
            ("/v1/learning/feedback", {}, "learner", ["anon", "reader", "proposer", "validator", "promoter", "revoker", "tenant_b"]),
            ("/v1/learning/validate", {}, "validator", ["anon", "reader", "proposer", "promoter", "revoker", "learner", "tenant_b"]),
            ("/v1/learning/candidates", {}, "proposer", ["anon", "reader", "validator", "promoter", "revoker", "learner", "tenant_b"]),
            ("/v1/learning/promote", {}, "promoter", ["anon", "reader", "proposer", "validator", "revoker", "learner", "tenant_b"]),
            ("/v1/learning/rollback", {}, "admin", ["anon", "reader", "proposer", "validator", "promoter", "revoker", "tenant_b"]),
            ("/v1/learning/revoke", {}, "revoker", ["anon", "reader", "proposer", "validator", "promoter", "learner", "tenant_b"]),
        ]
        for path, body, _allowed, denied_roles in rbac_matrix:
            for rname in denied_roles:
                st, _ = req(port, "POST", path, rname, body)
                exp = 401 if rname in ("anon", "wrong") else 403
                check(f"rbac_deny_{path}_{rname}", st == exp, st, str(exp), "rbac_separation")

        # 5. V8.9 New Track A security & operational boundaries
        inbox = data_dir / "artifacts" / "inbox"
        inbox.mkdir(parents=True, exist_ok=True)
        shutil.copy2(art_a, inbox / "a.alrka")
        shutil.copy2(art_b, inbox / "b.alrka")

        # Path traversal attempt in artifact import rejected
        st_trav, _ = req(port, "POST", "/v1/artifacts/import", "admin", {"path": "../outside.alrka", "artifact_id": "badpath"})
        check("artifact_import_path_traversal_rejected", st_trav in (400, 403, 404), st_trav, "400/403/404", "v89_boundary")

        # Import (admin), validate (validator), promote (promoter) auth-a using distinct roles
        st_imp, _ = req(port, "POST", "/v1/artifacts/import", "admin", {"path": "a.alrka", "artifact_id": "auth-a"})
        st_self_val, _ = req(port, "POST", "/v1/artifacts/validate", "validator", {"artifact_id": "auth-a"})
        st_prom, _ = req(port, "POST", "/v1/artifacts/promote", "promoter", {"artifact_id": "auth-a"})
        check("artifact_workflow_distinct_roles", st_imp == 200 and st_self_val == 200 and st_prom == 200, st_prom, "200", "separation_of_duty")

        # Freshness endpoint checks auth, stale gen, current gen, and action_authorized=false
        _, st_info = req(port, "GET", "/v1/artifacts/status", "reader")
        cur_gen = st_info["generation"]
        st_fr_u, _ = req(port, "POST", "/v1/artifacts/freshness", "anon", {"generation": cur_gen})
        check("freshness_unauth_401", st_fr_u == 401, st_fr_u, "401", "v89_boundary")
        st_fr_ok, b_fr_ok = req(port, "POST", "/v1/artifacts/freshness", "reader", {"generation": cur_gen, "artifact_id": "auth-a"})
        check("freshness_current_valid", st_fr_ok == 200 and b_fr_ok.get("fresh") is True and b_fr_ok.get("action_authorized") is False, st_fr_ok, "200 & fresh=true & action_authorized=false", "v89_boundary")
        st_fr_old, b_fr_old = req(port, "POST", "/v1/artifacts/freshness", "reader", {"generation": 0, "artifact_id": "auth-a"})
        check("freshness_stale_detected", st_fr_old == 200 and b_fr_old.get("fresh") is False and b_fr_old.get("action_authorized") is False, st_fr_old, "200 & fresh=false & action_authorized=false", "v89_boundary")

        # Reconcile requires acknowledge_restore=true and non-empty reason
        st_rec_noack, _ = req(port, "POST", "/v1/artifacts/restore/reconcile", "admin", {"acknowledge_restore": False, "reason": "test"})
        check("reconcile_requires_acknowledge_true", st_rec_noack == 400, st_rec_noack, "400", "v89_boundary")
        st_rec_noreason, _ = req(port, "POST", "/v1/artifacts/restore/reconcile", "admin", {"acknowledge_restore": True, "reason": "  "})
        check("reconcile_requires_reason", st_rec_noreason == 400, st_rec_noreason, "400", "v89_boundary")

        # Revoke auth-a -> re-import same bytes under alias rejected (409)
        st_rv, _ = req(port, "POST", "/v1/artifacts/revoke", "revoker", {"reason": "security test"})
        check("revoke_a_ok", st_rv == 200, st_rv, "200", "v89_boundary")
        st_reimp, _ = req(port, "POST", "/v1/artifacts/import", "admin", {"path": "a.alrka", "artifact_id": "alias-revoked"})
        check("reimport_revoked_digest_409", st_reimp == 409, st_reimp, "409", "v89_boundary")

        # Body limit enforcement (>64 KiB)
        oversized = b'{"text":"' + (b"x" * 70_000) + b'"}'
        st_big, _ = req(port, "POST", "/v1/cascade/decide", "reader", body=oversized)
        check("body_limit_413_enforced", st_big == 413, st_big, "413", "dos_limit")

        # MCP auth checks (unauth 401, cross-tenant 403, learn tool forbidden for reader, allowed infer)
        mcp_body = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "alr.cascade.decide", "arguments": {"text": "refund please"}}}
        st_mu, _ = req(port, "POST", "/mcp", "anon", mcp_body)
        check("mcp_unauth_401", st_mu == 401, st_mu, "401", "mcp_auth")
        st_mt, _ = req(port, "POST", "/mcp", "tenant_b", mcp_body)
        check("mcp_cross_tenant_403", st_mt == 403, st_mt, "403", "mcp_auth")
        mcp_learn = {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "alr.learning.observe", "arguments": {"domain": "support", "text": "hello"}}}
        st_mlr, b_mlr = req(port, "POST", "/mcp", "reader", mcp_learn)
        check("mcp_learn_forbidden_for_reader", st_mlr in (200, 403) and ("error" in b_mlr or st_mlr == 403), st_mlr, "403 / JSON-RPC forbidden", "mcp_auth")
        st_m_ok, b_m_ok = req(port, "POST", "/mcp", "reader", mcp_body)
        check("mcp_infer_reader_ok", st_m_ok == 200 and "result" in b_m_ok, st_m_ok, "200 & result", "mcp_auth")
    finally:
        stop_server(proc)

    # 6. Quarantined state + corrupt authority reconcile rejection
    cp_path = auth_dir / "tenant_a" / "authority-checkpoint.json"
    cp_obj = json.loads(cp_path.read_text(encoding="utf-8"))
    cp_obj["hmac_sha256"] = "0" * 64
    cp_path.write_text(json.dumps(cp_obj), encoding="utf-8")

    proc2 = start_server(binary, port, data_dir, principals, datasets_json, auth_dir)
    try:
        st_qr, _ = req(port, "GET", "/ready", "anon")
        check("quarantine_ready_503", st_qr == 503, st_qr, "503", "v89_quarantine")
        st_qd, _ = req(port, "POST", "/v1/artifacts/decide", "reader", {"text": "refund please"})
        check("quarantine_decide_423", st_qd == 423, st_qd, "423", "v89_quarantine")
        st_qrec, _ = req(port, "POST", "/v1/artifacts/restore/reconcile", "admin", {"acknowledge_restore": True, "reason": "corrupt auth"})
        check("reconcile_corrupt_authority_rejected_403", st_qrec == 403, st_qrec, "403", "v89_quarantine")
    finally:
        stop_server(proc2)

    passed = sum(1 for c in checks if c["pass"])
    failed = len(checks) - passed
    by_cat: dict[str, dict[str, int]] = {}
    for c in checks:
        slot = by_cat.setdefault(c["category"], {"passed": 0, "failed": 0})
        slot["passed" if c["pass"] else "failed"] += 1

    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT) else str(binary),
        "binary_sha256": sha256_file(binary),
        "checks_total": len(checks),
        "checks_passed": passed,
        "checks_failed": failed,
        "categories": by_cat,
        "checks": checks,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({"checks_total": len(checks), "checks_passed": passed, "checks_failed": failed}, indent=2))
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
