"""V8.9 Track H: 24-Step Integrated End-to-End Release Qualification Campaign.

Runs purely against frozen V8.9 release executables (`alr-serve-minimal.exe`,
`alr-serve-semantic.exe`, `alr.exe`) without accessing `final_test` or `sealed_final`.
Outputs machine-readable evidence to `data/audit/v8/v8.9-release-e2e.json`.
"""

from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
HMAC_KEY = "v89-e2e-hmac-secret"

KEYS = {
    "admin": "v89-e2e-admin-key-000001",
    "proposer": "v89-e2e-proposer-key-002",
    "validator": "v89-e2e-validator-key-03",
    "promoter": "v89-e2e-promoter-key-004",
    "revoker": "v89-e2e-revoker-key-0005",
    "learner": "v89-e2e-learner-key-0006",
    "reader": "v89-e2e-reader-key-00007",
    "other": "v89-e2e-other-key-000008",
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def copy_clean_tree(src: Path, dst: Path) -> None:
    if dst.exists():
        shutil.rmtree(dst)
    dst.mkdir(parents=True, exist_ok=True)
    for item in src.iterdir():
        if item.name in {".alr-writer.lock", ".alr-writer.owner.json"}:
            continue
        target = dst / item.name
        if item.is_dir():
            copy_clean_tree(item, target)
        else:
            shutil.copy2(item, target)


_CONNS: dict[int, http.client.HTTPConnection] = {}


def req(port: int, method: str, path: str, role: str | None = None, body: dict | None = None) -> tuple[int, dict]:
    hdrs: dict[str, str] = {"Connection": "keep-alive"}
    if role == "other":
        hdrs["Authorization"] = f"Bearer {KEYS['admin']}"
        hdrs["X-ALR-Tenant"] = "tenant_other"
    elif role and KEYS.get(role):
        hdrs["Authorization"] = f"Bearer {KEYS[role]}"
    raw_body = None
    if body is not None:
        hdrs["Content-Type"] = "application/json"
        raw_body = json.dumps(body).encode("utf-8")
    for attempt in range(2):
        conn = _CONNS.get(port)
        if conn is None:
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
            _CONNS[port] = conn
        try:
            conn.request(method, path, body=raw_body, headers=hdrs)
            resp = conn.getresponse()
            raw = resp.read()
            if resp.will_close:
                conn.close()
                _CONNS.pop(port, None)
            try:
                parsed = json.loads(raw.decode("utf-8")) if raw else {}
            except ValueError:
                parsed = {}
            return resp.status, parsed
        except (OSError, http.client.HTTPException):
            try:
                conn.close()
            except Exception:
                pass
            _CONNS.pop(port, None)
            if attempt == 0:
                continue
            raise
    raise RuntimeError("unreachable")


def make_env(port: int, data_dir: Path, principals: Path, datasets_json: Path, auth_dir: Path, ref_corpus: Path, extra: dict[str, str] | None = None) -> dict[str, str]:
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
        "ALR_LEARNING_BACKGROUND": str(datasets_json.parent / "bg-oob-corpus.jsonl"),
        "ALR_LEARNING_PERSIST_TEXT": "on",
        "ALR_LEARNING_DOMAIN": "banking",
        "ALR_LEARNING_MIN_TRAIN_ROWS": "4",
        "ALR_LEARNING_MIN_VALIDATION_ROWS": "10",
        "ALR_LEARNING_MIN_ACCURACY": "0.40",
        "ALR_LEARNING_MAX_FAR": "0.60",
        "ALR_LEARNING_TARGET_FAR": "0.60",
        "ALR_LEARNING_MIN_COVERAGE": "0.10",
        "ALR_LEARNING_WORKER_MS": "50",
        "ALR_TEACHER": "on",
        "ALR_TEACHER_PROVIDER": "local_reference",
        "ALR_TEACHER_CORPUS": str(ref_corpus),
        "ALR_TEACHER_TENANTS": "tenant_a",
        "ALR_CASCADE": "on",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
        "ALR_ARTIFACT_MAX_FAR": "0.50",
        "ALR_EVALUATION_DATASETS": datasets_json.read_text(encoding="utf-8"),
        "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
        "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
        "ALR_REVOCATION_AUTHORITY_ID": "v89-e2e-authority",
        "ALR_REVOCATION_HMAC_KEY": HMAC_KEY,
    })
    for k in ("ALR_API_KEY", "ALR_ARTIFACT_DIR", "ALR_LEARNING_DIR", "ALR_SEMANTIC_ESCALATION"):
        env.pop(k, None)
    if extra:
        env.update(extra)
    return env


def start_serve(binary: Path, env: dict[str, str], port: int) -> subprocess.Popen:
    proc = subprocess.Popen([str(binary)], env=env, cwd=str(ROOT), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.time() + 15.0
    while time.time() < deadline:
        if proc.poll() is not None:
            o, e = proc.communicate(timeout=5)
            raise RuntimeError(f"early exit rc={proc.returncode}: {e}\n{o}")
        try:
            st, _ = req(port, "GET", "/health")
            if st == 200:
                return proc
        except OSError:
            time.sleep(0.05)
    stop_serve(proc)
    raise RuntimeError("startup timeout")


def stop_serve(proc: subprocess.Popen) -> None:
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
    parser.add_argument("--minimal", default=str(ROOT / "target" / "v89-frozen" / "alr-serve-minimal.exe"))
    parser.add_argument("--semantic", default=str(ROOT / "target" / "v89-frozen" / "alr-serve-semantic.exe"))
    parser.add_argument("--cli", default=str(ROOT / "target" / "v89-frozen" / "alr.exe"))
    parser.add_argument("--out", default=str(AUDIT / "v8.9-release-e2e.json"))
    args = parser.parse_args()

    minimal = Path(args.minimal).resolve()
    semantic = Path(args.semantic).resolve()
    cli = Path(args.cli).resolve()
    for p in (minimal, semantic, cli):
        if not p.is_file():
            raise FileNotFoundError(f"missing frozen binary: {p}")

    work = ROOT / "target" / "v89-e2e"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)

    fixtures = work / "fixtures"
    subprocess.run(
        ["cargo", "run", "-p", "alr-serving", "--example", "v8_9_make_fixtures", "--", str(fixtures)],
        cwd=str(ROOT),
        check=True,
    )
    base_ds = json.loads((fixtures / "datasets.json").read_text(encoding="utf-8"))
    val_ds_path = ROOT / "models" / "frozen" / "v8.5" / "evaluation" / "learning-validation.jsonl"
    base_ds.append({
        "dataset_id": "banking",
        "path": str(val_ds_path.resolve()),
        "sha256": sha256_file(val_ds_path),
        "split": "operational_eval",
        "notes": "v8.5 banking learning validation",
    })
    datasets_json = work / "datasets.json"
    datasets_json.write_text(json.dumps(base_ds, indent=2), encoding="utf-8")
    bg_base = [
        "weather forecast heavy rain tomorrow morning",
        "order pepperoni cheese pizza with extra basil",
        "champion soccer team wins league trophy final",
        "astronomy telescope views distant spiral galaxy",
        "bake chocolate chip cookies at moderate heat",
        "classical symphony orchestra concert ticket",
        "mountain hiking boots waterproof leather trail",
        "fresh roasted espresso beans morning coffee",
        "planting tomato seedlings in spring garden soil",
        "bicycle tire pressure pump repair kit",
        "ocean tides influenced by lunar gravitation",
        "piano sonata practice sheet music beginner",
        "ceramic pottery wheel glazing kiln temperature",
        "migratory birds flying south before winter",
        "stainless steel skillet cooking salmon fillet",
        "history museum ancient marble sculpture gallery",
        "library catalog borrowing science fiction novel",
        "national park pine forest camping tent",
    ]
    bg_texts = [f"{t} sample variant {idx}" for idx, t in enumerate(bg_base * 10)]
    (work / "bg-oob-corpus.jsonl").write_text("\n".join(json.dumps({"text": t}) for t in bg_texts) + "\n", encoding="utf-8")
    ref_corpus = ROOT / "models" / "frozen" / "v8.5" / "teacher-evidence" / "reference-corpus.jsonl"

    principals = work / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "admin", "tenant": "tenant_a", "api_key": KEYS["admin"], "permissions": ["infer", "admin", "learn", "teach", "propose", "validate", "promote", "revoke"]},
        {"actor": "proposer", "tenant": "tenant_a", "api_key": KEYS["proposer"], "permissions": ["infer", "propose"]},
        {"actor": "validator", "tenant": "tenant_a", "api_key": KEYS["validator"], "permissions": ["infer", "validate"]},
        {"actor": "promoter", "tenant": "tenant_a", "api_key": KEYS["promoter"], "permissions": ["infer", "promote"]},
        {"actor": "revoker", "tenant": "tenant_a", "api_key": KEYS["revoker"], "permissions": ["infer", "revoke"]},
        {"actor": "learner", "tenant": "tenant_a", "api_key": KEYS["learner"], "permissions": ["infer", "learn"], "kind": "human"},
        {"actor": "reader", "tenant": "tenant_a", "api_key": KEYS["reader"], "permissions": ["infer"]},
    ]), encoding="utf-8")

    steps: list[dict] = []
    action_auth_violations = 0

    def record(num: int, name: str, ok: bool, detail: dict | None = None) -> None:
        steps.append({"step": num, "name": name, "pass": bool(ok), "detail": detail or {}})

    # Step 1: CLI models verify
    r1 = subprocess.run([str(cli), "models", "verify"], cwd=str(ROOT), capture_output=True, text=True)
    record(1, "cli_models_verify_local_onnx_weights", r1.returncode == 0, {"exit_code": r1.returncode})

    data_dir = work / "data"
    data_dir.mkdir(parents=True, exist_ok=True)
    auth_dir = work / "authority"
    auth_dir.mkdir(parents=True, exist_ok=True)
    port = 4040
    env_main = make_env(port, data_dir, principals, datasets_json, auth_dir, ref_corpus)

    # Step 2: Doctor read-only on cold clean data dir
    d2 = subprocess.run([str(minimal), "doctor", "--read-only", "--json"], env=env_main, cwd=str(ROOT), capture_output=True, text=True)
    record(2, "minimal_doctor_readonly_clean", d2.returncode == 0, {"exit_code": d2.returncode})

    # Step 3: Start primary minimal server
    proc = start_serve(minimal, env_main, port)
    try:
        st3, b3 = req(port, "GET", "/ready")
        record(3, "primary_serve_ready_with_external_authority", st3 == 200 and b3.get("status") == "ready", b3)

        # Step 4: Second writer fails startup without corrupting live dir
        env_dup = dict(env_main)
        env_dup["ALR_PORT"] = "4041"
        r4 = subprocess.run([str(minimal)], env=env_dup, cwd=str(ROOT), capture_output=True, text=True)
        record(4, "second_writer_blocked_by_os_lock", r4.returncode != 0, {"exit_code": r4.returncode})

        # Step 5: Auth anon 401 & cross-tenant 403
        s5a, _ = req(port, "GET", "/v1/artifacts/status")
        s5b, _ = req(port, "GET", "/v1/artifacts/status", "other")
        record(5, "auth_unauth_401_and_cross_tenant_403", s5a == 401 and s5b == 403, {"unauth": s5a, "cross_tenant": s5b})

        # Step 6: Read-only doctor inspects lock while primary active
        d6 = subprocess.run([str(minimal), "doctor", "--read-only", "--json"], env=env_main, cwd=str(ROOT), capture_output=True, text=True)
        record(6, "readonly_doctor_reports_active_writer", d6.returncode == 0 and "LockedByActiveWriter" in d6.stdout, {"exit_code": d6.returncode})

        # Step 7: Propose/validate/promote artifact e2e-a
        inbox = data_dir / "artifacts" / "inbox"
        inbox.mkdir(parents=True, exist_ok=True)
        shutil.copy2(fixtures / "art_a.alrka", inbox / "a.alrka")
        shutil.copy2(fixtures / "art_b.alrka", inbox / "b.alrka")
        r7a, _ = req(port, "POST", "/v1/artifacts/import", "admin", {"path": "a.alrka", "artifact_id": "e2e-a"})
        r7b, _ = req(port, "POST", "/v1/artifacts/validate", "validator", {"artifact_id": "e2e-a"})
        r7c, b7c = req(port, "POST", "/v1/artifacts/promote", "promoter", {"artifact_id": "e2e-a"})
        record(7, "artifact_separation_of_duty_promote", r7a == 200 and r7b == 200 and r7c == 200, b7c)
        gen_a = b7c.get("generation", 0)

        # Step 8: Decision & action_authorized=false
        r8, b8 = req(port, "POST", "/v1/artifacts/decide", "reader", {"text": "refund please", "consistency": "strong"})
        if b8.get("action_authorized") is True:
            action_auth_violations += 1
        record(8, "strong_artifact_decision_non_authorizing", r8 == 200 and b8.get("decision", {}).get("accepted") is True and b8.get("action_authorized") is False, b8)

        # Step 9: Freshness check matches active generation
        r9, b9 = req(port, "POST", "/v1/artifacts/freshness", "reader", {"generation": gen_a, "artifact_id": "e2e-a"})
        if b9.get("action_authorized") is True:
            action_auth_violations += 1
        record(9, "freshness_revalidation_current_gen", r9 == 200 and b9.get("fresh") is True and b9.get("action_authorized") is False, b9)

        # Step 10: Warm T0 verified cascade cache
        req(port, "POST", "/v1/cascade/decide", "reader", {"text": "refund please"})
        r10, b10 = req(port, "POST", "/v1/cascade/decide", "reader", {"text": "refund please"})
        record(10, "cascade_t0_verified_cache_hit", r10 == 200 and b10.get("tier") == "t0_verified_cache" and b10.get("action_authorized") is False, b10)

        # Step 11: Dynamic Choice accepts in-set and abstains on OOD
        r11a, b11a = req(port, "POST", "/v1/dynamic/choice", "reader", {"state": "forgot card pin", "criteria": [{"label": "pin_reset", "description": "forgot card pin"}, {"label": "card_arrival", "description": "delayed card delivery"}]})
        r11b, b11b = req(port, "POST", "/v1/dynamic/choice", "reader", {"state": "pepperoni cheese pizza crust", "criteria": [{"label": "pin_reset", "description": "forgot card pin"}, {"label": "card_arrival", "description": "delayed card delivery"}]})
        record(11, "dynamic_choice_in_set_and_ood_abstain", r11a == 200 and b11a.get("choice") == "pin_reset" and r11b == 200 and b11b.get("abstained") is True, {"in_set": b11a.get("choice"), "ood_abstained": b11b.get("abstained")})

        # Step 12: Dynamic Noul 4 states (TRUE, FALSE, UNKNOWN, CONFLICTING_EVIDENCE)
        n_states = []
        for s_txt, p_txt in [
            ("Door is locked and secure.", "Door is locked."),
            ("Door is open and never locked.", "Door is locked."),
            ("Weather is sunny today.", "Door is locked."),
            ("Door is locked. Guard confirmed door is not locked.", "Door is locked."),
        ]:
            _, nb = req(port, "POST", "/v1/dynamic/noul", "reader", {"state": s_txt, "proposition": p_txt})
            n_states.append(nb.get("state") or nb.get("decision_state"))
        record(12, "dynamic_noul_four_states_distinct", len(set(n_states)) == 4, {"states": n_states})

        # Step 13: Dynamic Score monotone rubric
        r13, b13 = req(port, "POST", "/v1/dynamic/score", "reader", {"state": "excellent clear fast helpful support", "criteria": [{"label": "poor", "description": "slow broken"}, {"label": "good", "description": "excellent clear helpful"}]})
        record(13, "dynamic_score_rubric", r13 == 200 and b13.get("action_authorized") is False and b13.get("monotone") is True, b13)

        # Step 14: Skill propose -> validate -> promote -> decide
        s14a, b14a = req(port, "POST", "/v1/knowledge/proposals", "proposer", {
            "skill_id": "e2e-sk1",
            "intent": "vip_escalation",
            "domain": "support",
            "examples": [
                {"text": "escalate vip priority desk", "label": "vip_escalation"},
                {"text": "vip priority escalation request", "label": "vip_escalation"},
                {"text": "order pepperoni pizza", "label": "other"},
                {"text": "check weekend weather", "label": "other"},
            ],
            "positive_checks": ["escalate vip priority desk", "vip priority escalation request"],
            "negative_checks": ["order pepperoni pizza", "check weekend weather"],
        })
        sk1_ver = int(b14a.get("version", 1))
        s14b, _ = req(port, "POST", "/v1/knowledge/validate", "validator", {"skill_id": "e2e-sk1", "version": sk1_ver})
        s14c, _ = req(port, "POST", "/v1/knowledge/promote", "promoter", {"skill_id": "e2e-sk1", "version": sk1_ver})
        s14d, b14d = req(port, "POST", "/v1/skills/decide", "reader", {"text": "escalate vip priority desk", "domain": "support"})
        record(14, "knowledge_skill_lifecycle_and_decision", s14a == 200 and s14b == 200 and s14c == 200 and s14d == 200 and b14d.get("decision", {}).get("matched") is True, b14d)

        # Step 15: Learning observe -> feedback (60 rows across 3 classes -> >=10 held-out val) -> compile -> approve dataset -> validate -> promote -> rollback
        seed_rows = [
            ("the atm swallowed my card", "card_swallowed"),
            ("my debit card is stuck in the atm", "card_swallowed"),
            ("the transfer never arrived in my account", "transfer_not_received"),
            ("my recipient did not get the money i sent", "transfer_not_received"),
            ("cancel the subscription i started last week", "cancel_subscription"),
            ("stop recurring subscription payment immediately", "cancel_subscription"),
        ]
        for idx in range(500):
            txt, lbl = seed_rows[idx % len(seed_rows)]
            so, bo = req(port, "POST", "/v1/learning/observe", "learner", {"text": f"{txt} e2e {idx}", "domain": "banking", "local_confidence": 0.2})
            if so == 200 and bo.get("observation_id"):
                sf, bf = req(port, "POST", "/v1/learning/feedback", "learner", {"observation_id": bo["observation_id"], "label": lbl, "source": "trusted_operational"})
                if sf != 200:
                    raise RuntimeError(f"e2e feedback failed: status={sf} body={bf}")
        rc15, bc15 = req(port, "POST", "/v1/learning/candidates", "proposer", {"domain": "banking"})
        cid15 = bc15.get("candidate_id", "")
        if rc15 == 200 and cid15:
            req(port, "POST", "/v1/learning/datasets/approve", "admin", {"dataset_id": "learning:banking"})
        rv15, bv15 = req(port, "POST", "/v1/learning/validate", "validator", {"candidate_id": cid15}) if cid15 else (0, {})
        rp15, bp15 = req(port, "POST", "/v1/learning/promote", "promoter", {"candidate_id": cid15}) if (rv15 == 200 and bv15.get("validated")) else (0, {})
        rb15, _ = req(port, "POST", "/v1/learning/rollback", "admin") if rp15 == 200 else (0, {})
        record(15, "autonomous_learning_full_governed_loop", rc15 == 200 and rv15 == 200 and bv15.get("validated") is True and rp15 == 200 and rb15 == 200, {"compile_http": rc15, "compile_body": bc15, "candidate_id": cid15, "validate": bv15, "promote_http": rp15, "rollback_http": rb15})

        # Take pre-revocation snapshot of e2e-a active state for Step 20 anti-resurrection check!
        pre_revoke_backup = work / "pre_revoke_backup"
        copy_clean_tree(data_dir, pre_revoke_backup)

        # Step 16: Promote e2e-b -> strong decide -> revoke e2e-b -> cache wiped -> freshness old gen false
        req(port, "POST", "/v1/artifacts/import", "admin", {"path": "b.alrka", "artifact_id": "e2e-b"})
        req(port, "POST", "/v1/artifacts/validate", "validator", {"artifact_id": "e2e-b"})
        req(port, "POST", "/v1/artifacts/promote", "promoter", {"artifact_id": "e2e-b"})
        req(port, "POST", "/v1/cascade/decide", "reader", {"text": "refund please"})
        r16_rev, _ = req(port, "POST", "/v1/artifacts/revoke", "revoker", {"reason": "e2e revoke"})
        r16_cas, b16_cas = req(port, "POST", "/v1/cascade/decide", "reader", {"text": "refund please"})
        r16_fr, b16_fr = req(port, "POST", "/v1/artifacts/freshness", "reader", {"generation": gen_a, "artifact_id": "e2e-a"})
        record(16, "revocation_wipes_cache_and_invalidates_old_freshness", r16_rev == 200 and r16_cas == 200 and b16_cas.get("tier") != "t0_verified_cache" and not b16_cas.get("accepted") and r16_fr == 200 and b16_fr.get("fresh") is False, {"tier": b16_cas.get("tier"), "fresh": b16_fr.get("fresh")})

        # Step 17: Revoked digest alias re-import blocked 409
        r17, _ = req(port, "POST", "/v1/artifacts/import", "admin", {"path": "b.alrka", "artifact_id": "alias-b"})
        record(17, "revoked_digest_alias_import_rejected_409", r17 == 409, {"status": r17})

        # Step 18: MCP JSON-RPC parity + permission gate
        r18a, b18a = req(port, "POST", "/mcp", "reader", {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "alr.dynamic.noul", "arguments": {"state": "Audit locked.", "proposition": "Audit locked."}}})
        r18b, b18b = req(port, "POST", "/mcp", "reader", {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "alr.learning.observe", "arguments": {"domain": "banking", "text": "test"}}})
        record(18, "mcp_jsonrpc_parity_and_rbac", r18a == 200 and "result" in b18a and ("error" in b18b or r18b == 403), {"noul_http": r18a, "learn_denied": "error" in b18b})

        # Step 24a: Diagnostics snapshot before stop
        r24, b24 = req(port, "GET", "/v1/diagnostics", "reader")
    finally:
        stop_serve(proc)

    # Step 19: Clean shutdown released writer locks -> read-only doctor exit 0 Unlocked
    d19 = subprocess.run([str(minimal), "doctor", "--read-only", "--json"], env=env_main, cwd=str(ROOT), capture_output=True, text=True)
    record(19, "clean_shutdown_releases_writer_locks", d19.returncode == 0 and "Unlocked(" in d19.stdout, {"exit_code": d19.returncode})

    # Step 20 & 21: Pre-revocation backup restore -> fail-closed quarantine -> non-admin 403 -> admin reconcile restores clean!
    copy_clean_tree(pre_revoke_backup, data_dir)
    proc2 = start_serve(minimal, env_main, port)
    try:
        r20a, b20a = req(port, "GET", "/ready")
        r20b, _ = req(port, "POST", "/v1/artifacts/decide", "reader", {"text": "refund please"})
        record(20, "restored_pre_revocation_backup_fails_closed", r20a == 503 and b20a.get("status") == "quarantined" and r20b == 423, {"ready": r20a, "decide": r20b})

        r21a, _ = req(port, "POST", "/v1/artifacts/restore/reconcile", "promoter", {"acknowledge_restore": True, "reason": "nonadmin"})
        r21b, b21b = req(port, "POST", "/v1/artifacts/restore/reconcile", "admin", {"acknowledge_restore": True, "reason": "e2e authorized recovery"})
        r21c, _ = req(port, "GET", "/ready")
        r21d, _ = req(port, "POST", "/v1/artifacts/import", "admin", {"path": "b.alrka", "artifact_id": "post-rec-alias-b"})
        record(21, "admin_reconcile_recovers_cleanly_while_revoked_digest_blocked", r21a == 403 and r21b == 200 and r21c == 200 and r21d == 409, b21b)
    finally:
        stop_serve(proc2)

    # Step 22: CLI frozen v8.4 verify-only check (no mutation to models/frozen, no final_test access)
    v84_mf = ROOT / "models" / "frozen" / "v8.4" / "submission-manifest.json"
    v84_pre = sha256_file(v84_mf)
    r22 = subprocess.run([str(cli), "final-eval", "--manifest", str(v84_mf), "--out", str(work / "v84_verify.json"), "--verify-only"], cwd=str(ROOT), capture_output=True, text=True)
    v84_res = json.loads((work / "v84_verify.json").read_text(encoding="utf-8")) if r22.returncode == 0 else {}
    record(22, "cli_final_eval_verify_only_v84_zero_mutation", r22.returncode == 0 and v84_res.get("input_files_unchanged") is True and sha256_file(v84_mf) == v84_pre, {"exit_code": r22.returncode, "unchanged": v84_res.get("input_files_unchanged")})

    # Step 23: Frozen semantic runtime with real ONNX e5-small-int8
    sem_dir = work / "semantic_data"
    sem_dir.mkdir(parents=True, exist_ok=True)
    env_sem = make_env(4042, sem_dir, principals, datasets_json, work / "sem_auth", ref_corpus, {"ALR_REVOCATION_REQUIRE_AUTHORITY": "false", "ALR_SEMANTIC_MODEL": "e5-small-int8", "ALR_SEMANTIC_ESCALATION": "on"})
    (work / "sem_auth").mkdir(parents=True, exist_ok=True)
    proc_sem = start_serve(semantic, env_sem, 4042)
    try:
        r23a, b23a = req(4042, "GET", "/v1/semantic/status", "reader")
        r23b, b23b = req(4042, "POST", "/v1/semantic/embed", "reader", {"text": "refund my order", "mode": "query"})
        emb_dim = b23b.get("dimension", 0) if r23b == 200 else 0
        record(23, "frozen_semantic_onnx_e5_small_int8_live", r23a == 200 and r23b == 200 and emb_dim == 384, {"dim": emb_dim, "status": b23a})
    finally:
        stop_serve(proc_sem)

    # Step 24: Diagnostics & action_authorized=false summary
    record(24, "diagnostics_and_zero_action_authorization_invariant", r24 == 200 and action_auth_violations == 0 and "restore" in b24, {"action_authorized_violations": action_auth_violations})

    passed = sum(1 for s in steps if s["pass"])
    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binaries": {
            "minimal": {"path": str(minimal.relative_to(ROOT)), "sha256": sha256_file(minimal)},
            "semantic": {"path": str(semantic.relative_to(ROOT)), "sha256": sha256_file(semantic)},
            "cli": {"path": str(cli.relative_to(ROOT)), "sha256": sha256_file(cli)},
        },
        "steps_total": len(steps),
        "steps_passed": passed,
        "steps_failed": len(steps) - passed,
        "steps": steps,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({"steps_total": len(steps), "steps_passed": passed, "steps_failed": len(steps) - passed}, indent=2))
    return 0 if passed == len(steps) else 1


if __name__ == "__main__":
    raise SystemExit(main())
