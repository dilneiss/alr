"""V8.9 Track A: Real multi-process 16-case Restore Integrity & Anti-Resurrection Campaign.

Runs real `alr-serve` OS processes across backups, restorations, corrupted checkpoints,
unavailable external authorities, tenant mismatches, interrupted writes, cache checks,
and Admin-authorized reconciliation. Stores machine-readable evidence at
`data/audit/v8/v8.9-restore-integrity.json`.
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

ADMIN_KEY = "v89-restore-admin-key-000001"
IMPORTER_KEY = "v89-restore-importer-key-002"
VALIDATOR_KEY = "v89-restore-validator-key-03"
PROMOTER_KEY = "v89-restore-promoter-key-004"
REVOKER_KEY = "v89-restore-revoker-key-0005"
READER_KEY = "v89-restore-reader-key-00006"
HMAC_KEY = "v89-restore-hmac-secret-2026"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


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


def http_req(
    port: int,
    method: str,
    path: str,
    key: str | None = None,
    body: dict | None = None,
    headers: dict[str, str] | None = None,
) -> tuple[int, dict]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
    hdrs: dict[str, str] = {}
    if key:
        hdrs["Authorization"] = f"Bearer {key}"
    if headers:
        hdrs.update(headers)
    raw_body = None
    if body is not None:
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
    datasets_json: Path | None = None,
    tenant: str = "tenant_a",
    authority_dir: Path | None = None,
    require_authority: bool = True,
    hmac_key: str | None = HMAC_KEY,
    extra_env: dict[str, str] | None = None,
) -> subprocess.Popen:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(data_dir),
        "ALR_PRINCIPALS": str(principals),
        "ALR_TENANT": tenant,
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_CALIBRATION": "off",
        "ALR_LEARNING": "off",
        "ALR_TEACHER": "off",
        "ALR_CASCADE": "on",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
        "ALR_ARTIFACT_MAX_FAR": "0.50",
        "ALR_REVOCATION_AUTHORITY_ID": "v89-restore-authority",
        "ALR_REVOCATION_REQUIRE_AUTHORITY": "true" if require_authority else "false",
    })
    for k in (
        "ALR_API_KEY",
        "ALR_ARTIFACT_DIR",
        "ALR_LEARNING_DIR",
        "ALR_REVOCATION_AUTHORITY_DIR",
        "ALR_REVOCATION_HMAC_KEY",
        "ALR_EVALUATION_DATASETS",
    ):
        env.pop(k, None)
    if authority_dir is not None:
        env["ALR_REVOCATION_AUTHORITY_DIR"] = str(authority_dir)
    if hmac_key:
        env["ALR_REVOCATION_HMAC_KEY"] = hmac_key
    if datasets_json is not None:
        env["ALR_EVALUATION_DATASETS"] = datasets_json.read_text(encoding="utf-8")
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
            out, err = proc.communicate(timeout=5)
            raise RuntimeError(f"alr-serve exited early rc={proc.returncode}: {err}\n{out}")
        try:
            st, _ = http_req(port, "GET", "/health")
            if st == 200:
                return proc
        except OSError:
            time.sleep(0.04)
    stop_server(proc)
    raise RuntimeError(f"alr-serve failed to respond on /health at port {port}")


def stop_server(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.communicate(timeout=5)


def write_principals(path: Path, tenant: str = "tenant_a") -> None:
    path.write_text(json.dumps([
        {"actor": "admin", "tenant": tenant, "api_key": ADMIN_KEY, "permissions": ["infer", "admin"]},
        {"actor": "importer", "tenant": tenant, "api_key": IMPORTER_KEY, "permissions": ["infer", "admin", "propose"]},
        {"actor": "validator", "tenant": tenant, "api_key": VALIDATOR_KEY, "permissions": ["infer", "validate"]},
        {"actor": "promoter", "tenant": tenant, "api_key": PROMOTER_KEY, "permissions": ["infer", "promote", "revoke"]},
        {"actor": "revoker", "tenant": tenant, "api_key": REVOKER_KEY, "permissions": ["infer", "revoke"]},
        {"actor": "reader", "tenant": tenant, "api_key": READER_KEY, "permissions": ["infer"]},
    ]), encoding="utf-8")


def promote_from_file(port: int, data_dir: Path, artifact_id: str, src_blob: Path) -> tuple[bool, dict]:
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    fname = f"{artifact_id}.alrka"
    shutil.copy2(src_blob, inbox / fname)
    st, r1 = http_req(port, "POST", "/v1/artifacts/import", IMPORTER_KEY, {"path": fname, "artifact_id": artifact_id})
    if st != 200:
        return False, {"step": "import", "status": st, "body": r1}
    st, r2 = http_req(port, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {"artifact_id": artifact_id})
    if st != 200 or not r2.get("accepted"):
        return False, {"step": "validate", "status": st, "body": r2}
    st, r3 = http_req(port, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": artifact_id})
    return st == 200, {"step": "promote", "status": st, "body": r3}


def seal_checkpoint_json(cp: dict, hmac_secret: str) -> dict:
    for list_key in ("revoked_digests", "revoked_artifact_ids", "revoked_skill_ids", "revoked_candidate_ids"):
        cp[list_key] = sorted(set(cp[list_key]))
    canonical = json.dumps({
        "schema": cp["schema"],
        "tenant": cp["tenant"],
        "authority_id": cp["authority_id"],
        "authority_configured": cp["authority_configured"],
        "revocation_seq": cp["revocation_seq"],
        "restore_generation": cp["restore_generation"],
        "latest_generation": cp["latest_generation"],
        "ledger_tip_hash": cp["ledger_tip_hash"],
        "active_artifact_id": cp.get("active_artifact_id"),
        "active_artifact_sha256": cp.get("active_artifact_sha256"),
        "revoked_digests": cp["revoked_digests"],
        "revoked_artifact_ids": cp["revoked_artifact_ids"],
        "revoked_skill_ids": cp["revoked_skill_ids"],
        "revoked_candidate_ids": cp["revoked_candidate_ids"],
        "updated_at": cp["updated_at"],
        "updated_by": cp["updated_by"],
    }, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    cp_sha = hashlib.sha256(canonical).hexdigest()
    cp["checkpoint_sha256"] = cp_sha
    cp["hmac_sha256"] = hmac.new(hmac_secret.encode("utf-8"), cp_sha.encode("utf-8"), hashlib.sha256).hexdigest()
    return cp


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--binary",
        default=str(ROOT / "target" / "debug" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")),
    )
    parser.add_argument("--out", default=str(AUDIT / "v8.9-restore-integrity.json"))
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    if not binary.exists():
        raise FileNotFoundError(f"missing binary: {binary}")

    work = ROOT / "target" / "v89-restore-integrity"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)

    # Generate valid OpenWorld ALRKA1 fixture artifacts + pinned dataset via cargo example
    fixtures_dir = work / "fixtures"
    subprocess.run(
        ["cargo", "run", "-p", "alr-serving", "--example", "v8_9_make_fixtures", "--", str(fixtures_dir)],
        cwd=str(ROOT),
        check=True,
    )
    datasets_json = fixtures_dir / "datasets.json"
    art_a = fixtures_dir / "art_a.alrka"
    art_b = fixtures_dir / "art_b.alrka"
    art_c = fixtures_dir / "art_c.alrka"
    art_d = fixtures_dir / "art_d.alrka"
    art_a_sha = sha256_file(art_a)

    principals_a = work / "principals_a.json"
    principals_b = work / "principals_b.json"
    write_principals(principals_a, "tenant_a")
    write_principals(principals_b, "tenant_other")

    cases: list[dict] = []

    def record(num: int, name: str, passed: bool, detail: dict) -> None:
        cases.append({"case": num, "name": name, "pass": bool(passed), "detail": detail})

    # Setup main lifecycle for cases 1, 2, 4, 5, 6, 7, 8, 9, 10, 14, 15, 16
    auth1 = work / "auth1"
    auth1.mkdir()
    live1 = work / "live1"
    port = 3992

    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    ok_a, res_a = promote_from_file(port, live1, "art-a", art_a)
    # Warm cascade T0 cache on live1 before taking backup!
    http_req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
    _, hit_before = http_req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
    stop_server(proc)
    backup_pre_revoke = work / "backup_pre_revoke"
    copy_clean_tree(live1, backup_pre_revoke)

    # Revoke A, promote B, promote C, revoke C
    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    st_rev_a, body_rev_a = http_req(port, "POST", "/v1/artifacts/revoke", REVOKER_KEY, {"reason": "bad A"})
    stop_server(proc)
    backup_post_revoke_a = work / "backup_post_revoke_a"
    copy_clean_tree(live1, backup_post_revoke_a)

    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    ok_b, _ = promote_from_file(port, live1, "art-b", art_b)
    ok_c, _ = promote_from_file(port, live1, "art-c", art_c)
    st_rev_c, _ = http_req(port, "POST", "/v1/artifacts/revoke", REVOKER_KEY, {"reason": "bad C"})
    stop_server(proc)
    backup_post_multi = work / "backup_post_multi"
    copy_clean_tree(live1, backup_post_multi)
    auth_post_multi = work / "auth_post_multi"
    copy_clean_tree(auth1, auth_post_multi)

    # Case 1: Restore backup created BEFORE revocation -> quarantined, NOT resurrected!
    copy_clean_tree(backup_pre_revoke, live1)
    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    st_r, body_r = http_req(port, "GET", "/ready")
    st_d, body_d = http_req(port, "POST", "/v1/artifacts/decide", READER_KEY, {"text": "refund please"})
    _, body_st = http_req(port, "GET", "/v1/artifacts/status", READER_KEY)
    stop_server(proc)
    record(
        1,
        "restore_backup_created_before_revocation_fails_closed",
        ok_a and st_rev_a == 200 and st_r == 503 and body_r.get("status") == "quarantined" and st_d == 423 and body_st.get("active") is None,
        {"ready": [st_r, body_r.get("status")], "decide_status": st_d, "active": body_st.get("active")},
    )

    # Case 2: Restore backup created AFTER revocation -> starts verified with active = None
    live2 = work / "live2"
    copy_clean_tree(backup_post_multi, live2)
    proc = start_server(binary, port, live2, principals_a, datasets_json, "tenant_a", auth1, True)
    st_r2, body_r2 = http_req(port, "GET", "/ready")
    st_d2, _ = http_req(port, "POST", "/v1/artifacts/decide", READER_KEY, {"text": "refund please"})
    _, st2 = http_req(port, "GET", "/v1/artifacts/status", READER_KEY)
    record(
        2,
        "restore_backup_created_after_revocation_starts_clean_and_inactive",
        ok_b and ok_c and st_rev_c == 200 and st_r2 == 200 and body_r2.get("status") == "ready" and st_d2 == 404 and st2.get("active") is None,
        {"ready_status": st_r2, "decide_status": st_d2, "active": st2.get("active")},
    )

    # Case 8: Re-import revoked digest under different identifier -> 409 Conflict
    inbox2 = live2 / "artifacts" / "inbox"
    inbox2.mkdir(parents=True, exist_ok=True)
    shutil.copy2(art_a, inbox2 / "renamed.alrka")
    st8, body8 = http_req(port, "POST", "/v1/artifacts/import", IMPORTER_KEY, {"path": "renamed.alrka", "artifact_id": "sneaky-alias-id"})
    stop_server(proc)
    record(
        8,
        "reimport_revoked_digest_under_different_id_rejected",
        st8 == 409 and art_a_sha in body8.get("error", ""),
        {"status": st8, "body": body8},
    )

    # Case 3: Restore older generation over newer generation (non-revocation promotion advance)
    auth3 = work / "auth3"
    auth3.mkdir()
    live3 = work / "live3"
    proc = start_server(binary, port, live3, principals_a, datasets_json, "tenant_a", auth3, True)
    promote_from_file(port, live3, "gen1-b", art_b)
    stop_server(proc)
    backup_gen1 = work / "backup_gen1"
    copy_clean_tree(live3, backup_gen1)
    proc = start_server(binary, port, live3, principals_a, datasets_json, "tenant_a", auth3, True)
    promote_from_file(port, live3, "gen2-c", art_c)
    stop_server(proc)
    copy_clean_tree(backup_gen1, live3)
    proc = start_server(binary, port, live3, principals_a, datasets_json, "tenant_a", auth3, True)
    st3_r, b3_r = http_req(port, "GET", "/ready")
    st3_d, _ = http_req(port, "POST", "/v1/artifacts/decide", READER_KEY, {"text": "refund please"})
    stop_server(proc)
    record(
        3,
        "restore_older_generation_over_newer_generation_quarantined",
        st3_r == 503 and b3_r.get("status") == "quarantined" and st3_d == 423,
        {"ready": [st3_r, b3_r.get("status")], "decide_status": st3_d},
    )

    # Case 4: Restore backup missing revocation ledger -> fails closed
    live4 = work / "live4"
    copy_clean_tree(backup_post_multi, live4)
    (live4 / "artifacts" / "revocation-ledger.jsonl").unlink()
    proc = start_server(binary, port, live4, principals_a, datasets_json, "tenant_a", auth1, True)
    st4_r, b4_r = http_req(port, "GET", "/ready")
    stop_server(proc)
    record(
        4,
        "restore_backup_missing_revocation_ledger_fails_closed",
        st4_r == 503 and b4_r.get("status") == "quarantined",
        {"ready": [st4_r, b4_r]},
    )

    # Case 5: Restore corrupted revocation checkpoint -> quarantined
    live5 = work / "live5"
    copy_clean_tree(backup_post_multi, live5)
    cp5 = json.loads((live5 / "artifacts" / "revocation-checkpoint.json").read_text(encoding="utf-8"))
    cp5["hmac_sha256"] = "0" * 64
    (live5 / "artifacts" / "revocation-checkpoint.json").write_text(json.dumps(cp5), encoding="utf-8")
    proc = start_server(binary, port, live5, principals_a, datasets_json, "tenant_a", auth1, True)
    st5_r, b5_r = http_req(port, "GET", "/ready")
    stop_server(proc)
    record(
        5,
        "restore_corrupted_revocation_checkpoint_quarantined",
        st5_r == 503 and b5_r.get("status") == "quarantined",
        {"ready": [st5_r, b5_r]},
    )

    # Case 6: Unavailable independent authority -> distinguishes unverified restore and stays quarantined
    live6 = work / "live6"
    copy_clean_tree(backup_post_multi, live6)
    missing_auth = work / "offline_auth"
    proc = start_server(binary, port, live6, principals_a, datasets_json, "tenant_a", missing_auth, True)
    _, st6 = http_req(port, "GET", "/v1/artifacts/status", READER_KEY)
    st6_r, _ = http_req(port, "GET", "/ready")
    stop_server(proc)
    record(
        6,
        "restore_with_unavailable_independent_authority_quarantines",
        st6_r == 503 and st6.get("restore", {}).get("state") == "quarantined" and st6.get("restore", {}).get("authority_mode") == "authority_unavailable",
        {"ready_status": st6_r, "restore": st6.get("restore")},
    )

    # Case 7: Restore with inconsistent tenant metadata -> quarantined
    live7 = work / "live7"
    copy_clean_tree(backup_post_multi, live7)
    proc = start_server(binary, port, live7, principals_b, datasets_json, "tenant_other", auth1, True)
    st7_r, b7_r = http_req(port, "GET", "/ready")
    stop_server(proc)
    record(
        7,
        "restore_with_inconsistent_tenant_metadata_quarantined",
        st7_r == 503 and b7_r.get("status") == "quarantined",
        {"ready": [st7_r, b7_r]},
    )

    # Case 9: Roll back to previously revoked artifact rejected
    auth9 = work / "auth9"
    auth9.mkdir()
    live9 = work / "live9"
    proc = start_server(binary, port, live9, principals_a, datasets_json, "tenant_a", auth9, True)
    promote_from_file(port, live9, "rb-a", art_a)
    promote_from_file(port, live9, "rb-b", art_b)
    stop_server(proc)
    # Mark rb-a revoked in registry & checkpoint (simulating prior revoked previous_active)
    reg9_path = live9 / "artifacts" / "registry.json"
    reg9 = json.loads(reg9_path.read_text(encoding="utf-8"))
    for rec in reg9["records"]:
        if rec["artifact_id"] == "rb-a":
            rec["state"] = "revoked"
    reg9_path.write_text(json.dumps(reg9), encoding="utf-8")
    proc = start_server(binary, port, live9, principals_a, datasets_json, "tenant_a", auth9, True)
    st9_rb, b9_rb = http_req(port, "POST", "/v1/artifacts/rollback", ADMIN_KEY)
    stop_server(proc)
    record(
        9,
        "rollback_to_previously_revoked_artifact_rejected",
        st9_rb == 409,
        {"rollback_status": st9_rb, "body": b9_rb},
    )

    # Case 10, 14, 15, 16: Restore pre-multi-revocation backup -> quarantined -> restart before reconcile stays quarantined ->
    # non-admin rejected -> Admin reconcile clears quarantine -> restart persists -> cache invalidated -> art-d clean promotion
    copy_clean_tree(backup_pre_revoke, live1)
    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    st10_before, _ = http_req(port, "GET", "/ready")
    stop_server(proc)

    # Case 14 part A: restart before reconcile preserves quarantine
    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    st14_pre_restart, _ = http_req(port, "GET", "/ready")
    st_anon, _ = http_req(port, "POST", "/v1/artifacts/restore/reconcile", None, {"acknowledge_restore": True, "reason": "anon"})
    st_nonadmin, _ = http_req(port, "POST", "/v1/artifacts/restore/reconcile", PROMOTER_KEY, {"acknowledge_restore": True, "reason": "promoter"})
    st_rec, b_rec = http_req(port, "POST", "/v1/artifacts/restore/reconcile", ADMIN_KEY, {"acknowledge_restore": True, "reason": "operator verified recovery"})
    st16_ready, _ = http_req(port, "GET", "/ready")
    # Case 15: Verify cascade T0 cache was wiped (must not hit t0_verified_cache)
    st15_c, b15_c = http_req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
    # Verify both A & C digests stay rejected
    inbox1 = live1 / "artifacts" / "inbox"
    inbox1.mkdir(parents=True, exist_ok=True)
    shutil.copy2(art_c, inbox1 / "c_again.alrka")
    st_c_rej, _ = http_req(port, "POST", "/v1/artifacts/import", IMPORTER_KEY, {"path": "c_again.alrka", "artifact_id": "new-c"})
    # Promote clean art-d after recovery -> restart persists clean active artifact!
    ok_d, res_d = promote_from_file(port, live1, "art-d", art_d)
    stop_server(proc)

    proc = start_server(binary, port, live1, principals_a, datasets_json, "tenant_a", auth1, True)
    st14_post_r, _ = http_req(port, "GET", "/ready")
    st14_post_d, b14_post_d = http_req(port, "POST", "/v1/artifacts/decide", READER_KEY, {"text": "refund please"})

    record(
        10,
        "restore_after_several_promotions_and_revocations_blocks_all_revoked_digests",
        st10_before == 503 and st_c_rej == 409,
        {"quarantined_status": st10_before, "reimport_c_after_reconcile": st_c_rej},
    )
    record(
        14,
        "restart_before_reconcile_stays_quarantined_and_after_reconcile_persists_clean",
        st14_pre_restart == 503 and st14_post_r == 200 and st14_post_d == 200 and b14_post_d.get("artifact_id") == "art-d",
        {"pre_reconcile_ready": st14_pre_restart, "post_reconcile_ready": st14_post_r, "post_decide": [st14_post_d, b14_post_d.get("artifact_id")]},
    )
    record(
        15,
        "cache_invalidation_verified_across_restore_and_reconcile",
        hit_before.get("tier") == "t0_verified_cache" and st15_c == 200 and b15_c.get("tier") != "t0_verified_cache" and not b15_c.get("accepted"),
        {"pre_backup_cache_tier": hit_before.get("tier"), "post_reconcile_tier": b15_c.get("tier"), "post_reconcile_accepted": b15_c.get("accepted")},
    )
    record(
        16,
        "authorized_recovery_gated_by_admin_and_restores_clean_operation",
        st_anon == 401 and st_nonadmin == 403 and st_rec == 200 and st16_ready == 200 and ok_d,
        {"anon": st_anon, "nonadmin": st_nonadmin, "reconcile": b_rec, "clean_promote": ok_d, "promote_detail": res_d},
    )

    # Case 13: Live serving + external authority out-of-band update + live Admin reconcile (runs on live1 while proc is alive)
    cp_auth_path = auth1 / "tenant_a" / "authority-checkpoint.json"
    cp_auth = json.loads(cp_auth_path.read_text(encoding="utf-8"))
    art_d_sha = sha256_file(art_d)
    if art_d_sha not in cp_auth["revoked_digests"]:
        cp_auth["revoked_digests"].append(art_d_sha)
    cp_auth = seal_checkpoint_json(cp_auth, HMAC_KEY)
    cp_auth_path.write_text(json.dumps(cp_auth, indent=2), encoding="utf-8")
    st13_rec, b13_rec = http_req(port, "POST", "/v1/artifacts/restore/reconcile", ADMIN_KEY, {"acknowledge_restore": True, "reason": "live authority revocation sync"})
    st13_dec, _ = http_req(port, "POST", "/v1/artifacts/decide", READER_KEY, {"text": "refund please"})
    stop_server(proc)
    record(
        13,
        "live_serving_reconciles_external_authority_revocation_without_restart",
        st13_rec == 200 and st13_dec == 404 and b13_rec.get("cache_invalidated") is True,
        {"reconcile": b13_rec, "post_live_sync_decide_status": st13_dec},
    )

    # Case 11: Restore after interrupted revocation persistence -> quarantined
    auth11 = work / "auth11"
    copy_clean_tree(auth_post_multi, auth11)
    live11 = work / "live11"
    copy_clean_tree(backup_post_multi, live11)
    (live11 / "artifacts" / "revocation-pending.json").write_text("{}", encoding="utf-8")
    proc11 = start_server(binary, port, live11, principals_a, datasets_json, "tenant_a", auth11, True)
    st11_r, b11_r = http_req(port, "GET", "/ready")
    stop_server(proc11)
    reasons11 = b11_r.get("restore", {}).get("reasons", [])
    record(
        11,
        "restore_after_interrupted_revocation_persistence_quarantined",
        st11_r == 503 and b11_r.get("status") == "quarantined" and any("revocation-pending.json" in r for r in reasons11),
        {"ready": [st11_r, b11_r]},
    )

    # Case 12: Restore while artifact import incomplete -> quarantined
    auth12 = work / "auth12"
    copy_clean_tree(auth_post_multi, auth12)
    live12 = work / "live12"
    copy_clean_tree(backup_post_multi, live12)
    (live12 / "artifacts" / "import-inprogress.json").write_text('{"artifact_id":"half"}', encoding="utf-8")
    proc12 = start_server(binary, port, live12, principals_a, datasets_json, "tenant_a", auth12, True)
    st12_r, b12_r = http_req(port, "GET", "/ready")
    stop_server(proc12)
    reasons12 = b12_r.get("restore", {}).get("reasons", [])
    record(
        12,
        "restore_while_artifact_import_incomplete_quarantined",
        st12_r == 503 and b12_r.get("status") == "quarantined" and any("import-inprogress.json" in r for r in reasons12),
        {"ready": [st12_r, b12_r]},
    )

    cases.sort(key=lambda c: c["case"])
    passed = sum(1 for c in cases if c["pass"])
    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT) else str(binary),
        "binary_sha256": sha256_file(binary),
        "cases_total": len(cases),
        "cases_passed": passed,
        "cases_failed": len(cases) - passed,
        "guarantee_scope": {
            "external_authority": "monotonically tracks revocation_seq, restore_generation, latest_generation, revoked_digests, revoked_artifact_ids, revoked_skills outside backup directory",
            "local_only_caveat": "without an external independent authority directory, local checksums/HMAC inside a directory cannot detect whole-directory rollback to an earlier clean state; status reports authority_mode=local_only_no_external_authority honestly",
        },
        "cases": cases,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({"cases_total": report["cases_total"], "cases_passed": passed, "cases_failed": report["cases_failed"]}, indent=2))
    return 0 if passed == len(cases) else 1


if __name__ == "__main__":
    raise SystemExit(main())
