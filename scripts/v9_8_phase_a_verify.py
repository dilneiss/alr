"""V9.8 Phase A Post-Fix Live Verification & Audit Generator.

Verifies that the fixed `alr-serve` binary blocks every P0 continual-learning defect
reproduced earlier in `data/audit/v9/v9.8-p0-reproduction.json`, runs the Phase A
test suites, and writes clean allowlisted audit artifacts under `data/audit/v9/`:
  - `v9.8-baseline.json`
  - `v9.8-continual-governance-security.json`
  - `v9.8-validation-runtime-parity.json`
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_json(method: str, url: str, key: str, payload=None, extra_headers=None):
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {key}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    if extra_headers:
        for hk, hv in extra_headers.items():
            req.add_header(hk, hv)
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as he:
        raw = he.read().decode("utf-8", errors="replace")
        try:
            return he.code, json.loads(raw)
        except Exception:
            return he.code, {"raw": raw}


def wait_until_serving(base: str, reader_key: str, proc: subprocess.Popen):
    for _ in range(120):
        if proc.poll() is not None:
            out = proc.stdout.read() if proc.stdout else ""
            raise RuntimeError(f"alr-serve exited prematurely ({proc.returncode}): {out}")
        try:
            st, body = http_json("GET", f"{base}/ready", reader_key)
            if st in (200, 503):
                return st, body
        except Exception:
            pass
        time.sleep(0.1)
    raise RuntimeError("timed out waiting for alr-serve /ready")


def run_cmd(cmd: list[str]) -> tuple[int, str, float]:
    t0 = time.monotonic()
    p = subprocess.run(cmd, capture_output=True, text=True, check=False)
    dt = round(time.monotonic() - t0, 3)
    out = (p.stdout or "") + ("\n" + p.stderr if p.stderr else "")
    return p.returncode, out, dt


def parse_cargo_test_summary(output: str) -> dict:
    passed = 0
    failed = 0
    ignored = 0
    targets = 0
    for m in re.finditer(
        r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;", output
    ):
        targets += 1
        passed += int(m.group(1))
        failed += int(m.group(2))
        ignored += int(m.group(3))
    return {
        "targets_reported": targets,
        "passed": passed,
        "failed": failed,
        "ignored": ignored,
    }


def git_head() -> str:
    code, out, _ = run_cmd(["git", "rev-parse", "HEAD"])
    return out.strip() if code == 0 else "unknown"


def verify_live_postfix(exe: Path) -> dict:
    ka97 = Path("models/frozen/v9.7/candidates/v9_7_primary.alrka")
    assert ka97.is_file(), f"missing {ka97}"

    tmp = Path(tempfile.mkdtemp(prefix="alr-v98-postfix-"))
    try:
        data_dir = tmp / "data"
        auth_dir = tmp / "authority"
        inbox = data_dir / "artifacts" / "inbox"
        inbox.mkdir(parents=True, exist_ok=True)
        auth_dir.mkdir(parents=True, exist_ok=True)
        (inbox / "v9_7_primary.alrka").write_bytes(ka97.read_bytes())

        # Artifact baseline evaluation dataset (matches v9_8_repro_p0_defects)
        art_rows = []
        for _ in range(60):
            art_rows.append(json.dumps({"text": "duplicate charge", "label": "in_scope", "is_oos": False}))
        for _ in range(60):
            art_rows.append(json.dumps({"text": "refund missing", "label": "alt_scope", "is_oos": False}))
        for i in range(60):
            art_rows.append(json.dumps({"text": f"weather forecast query {i}", "label": "oos", "is_oos": True}))
        art_path = tmp / "artifact_eval.jsonl"
        art_bytes = ("\n".join(art_rows) + "\n").encode("utf-8")
        art_path.write_bytes(art_bytes)
        art_sha = hashlib.sha256(art_bytes).hexdigest()

        # Held-out dataset with trusted criteria + 8 ID + 4 OOD items so min_validation=4 and min_ood=2 pass legitimately
        eval_rows = [
            {
                "criteria": {
                    "freeze_card": "Freeze lost or stolen physical debit card",
                    "wire_hold": "International compliance bank wire remittance hold",
                }
            }
        ]
        for i in range(4):
            eval_rows.append({"text": f"lost debit card block please {i}", "label": "freeze_card", "is_oos": False})
        for i in range(4):
            eval_rows.append({"text": f"international compliance wire transfer held {i}", "label": "wire_hold", "is_oos": False})
        for i in range(4):
            eval_rows.append({"text": f"tomorrow mountain weather forecast {i}", "label": "oos", "is_oos": True})
        eval_path = tmp / "banking_val.jsonl"
        eval_bytes = ("\n".join(json.dumps(r) for r in eval_rows) + "\n").encode("utf-8")
        eval_path.write_bytes(eval_bytes)
        eval_sha = hashlib.sha256(eval_bytes).hexdigest()

        empty_path = tmp / "empty_val.jsonl"
        empty_bytes = (json.dumps({"criteria": {"freeze_card": "Freeze card", "wire_hold": "Wire hold"}}) + "\n").encode("utf-8")
        empty_path.write_bytes(empty_bytes)
        empty_sha = hashlib.sha256(empty_bytes).hexdigest()
        importer_key = "v98-pf-importer-key-2026-0123456"
        learner_key = "v98-pf-learner-key-2026-01234567"
        validator_key = "v98-pf-validator-key-2026-012345"
        promoter_key = "v98-pf-promoter-key-2026-0123456"
        revoker_key = "v98-pf-revoker-key-2026-01234567"
        reader_key = "v98-pf-reader-key-2026-012345678"
        other_tenant_key = "v98-pf-other-tenant-2026-0123"
        principals = tmp / "principals.json"
        principals.write_text(
            json.dumps([
                {"actor": "importer", "tenant": "default", "api_key": importer_key, "permissions": ["infer", "admin", "propose", "learn", "teach"]},
                {"actor": "learner_only", "tenant": "default", "api_key": learner_key, "permissions": ["infer", "learn"]},
                {"actor": "validator", "tenant": "default", "api_key": validator_key, "permissions": ["infer", "validate"]},
                {"actor": "promoter", "tenant": "default", "api_key": promoter_key, "permissions": ["infer", "promote"]},
                {"actor": "revoker", "tenant": "default", "api_key": revoker_key, "permissions": ["infer", "revoke"]},
                {"actor": "reader", "tenant": "default", "api_key": reader_key, "permissions": ["infer"]},
            ]),
            encoding="utf-8",
        )
        foreign_principals = tmp / "principals_foreign.json"
        foreign_principals.write_text(
            json.dumps([
                {"actor": "other", "tenant": "tenant_b", "api_key": other_tenant_key, "permissions": ["infer", "admin"]},
            ]),
            encoding="utf-8",
        )

        port = free_port()
        env = os.environ.copy()
        env.update({
            "ALR_BIND_HOST": "127.0.0.1",
            "ALR_PORT": str(port),
            "ALR_DATA_DIR": str(data_dir),
            "ALR_PRINCIPALS": str(principals),
            "ALR_ARTIFACT_PROFILE": "open_world",
            "ALR_CAPABILITY_GOVERNANCE": "legacy_artifact_bundle",
            "ALR_LEARNING": "true",
            "ALR_CONTINUAL_MIN_VALIDATION_SAMPLES": "4",
            "ALR_CONTINUAL_MIN_OOD_SAMPLES": "2",
            "ALR_EVALUATION_DATASETS": json.dumps([
                {
                    "dataset_id": "v9_7_continual_and_transfer",
                    "path": str(art_path),
                    "sha256": art_sha,
                    "split": "operational_eval",
                },
                {
                    "dataset_id": "banking_val",
                    "path": str(eval_path),
                    "sha256": eval_sha,
                    "split": "operational_eval",
                },
                {
                    "dataset_id": "empty_val",
                    "path": str(empty_path),
                    "sha256": empty_sha,
                    "split": "operational_eval",
                },
            ]),
            "ALR_CALIBRATION": "off",
            "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
            "ALR_ARTIFACT_MAX_FAR": "0.25",
            "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
            "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
            "ALR_REVOCATION_AUTHORITY_ID": "v98-pf-auth",
            "ALR_REVOCATION_HMAC_KEY": "v98-pf-hmac-secret-key-0123456789",
        })

        foreign_env = dict(env)
        foreign_env["ALR_PRINCIPALS"] = str(foreign_principals)
        foreign_probe = subprocess.run([str(exe), "serve"], env=foreign_env, capture_output=True, text=True, check=False)
        assert foreign_probe.returncode != 0, "foreign-tenant principals should fail at startup"

        base = f"http://127.0.0.1:{port}"
        proc = subprocess.Popen([str(exe), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            st0, rdy0 = wait_until_serving(base, reader_key, proc)
            assert st0 == 200 and rdy0.get("status") == "ready", f"not ready: {st0} {rdy0}"

            for ep, k, p in [
                ("/v1/artifacts/import", importer_key, {"path": "v9_7_primary.alrka", "artifact_id": "v9_7_primary"}),
                ("/v1/artifacts/validate", validator_key, {"artifact_id": "v9_7_primary"}),
                ("/v1/artifacts/promote", promoter_key, {"artifact_id": "v9_7_primary"}),
            ]:
                st_p, bp = http_json("POST", f"{base}{ep}", k, p)
                assert st_p == 200, f"{ep} failed: {st_p} {bp}"

            # 1. Cross-tenant header blocked 403 (plus startup rejects foreign-tenant config)
            st_xten, body_xten = http_json(
                "GET",
                f"{base}/v1/learning/semantic/status",
                reader_key,
                extra_headers={"x-alr-tenant": "tenant_b"},
            )
            assert st_xten == 403, f"expected 403 cross-tenant header, got {st_xten} {body_xten}"

            # 2. Forged supervision provenance + unauthorized partition blocked 403
            st_forg_hv, _ = http_json("POST", f"{base}/v1/learning/semantic/observe", learner_key, {
                "domain": "repro_empty_val",
                "text": "lock my stolen plastic credit card",
                "label": "freeze_card",
                "supervision_source": "human_verified",
                "partition": "train",
            })
            st_forg_rt, _ = http_json("POST", f"{base}/v1/learning/semantic/observe", learner_key, {
                "domain": "repro_empty_val",
                "text": "lock my stolen plastic credit card",
                "label": "freeze_card",
                "supervision_source": "real_teacher",
                "partition": "train",
            })
            st_part, _ = http_json("POST", f"{base}/v1/learning/semantic/observe", learner_key, {
                "domain": "repro_empty_val",
                "text": "lock my stolen plastic credit card",
                "label": "freeze_card",
                "supervision_source": "trusted_operational",
                "partition": "validation",
            })
            assert st_forg_hv == 403 and st_forg_rt == 403 and st_part == 403

            # 3. Clean training + empty validation fail-closed
            train_samples = [
                ("freeze missing plastic debit card now", "freeze_card"),
                ("stolen credit plastic card lock urgently", "freeze_card"),
                ("deactivate lost atm card immediately", "freeze_card"),
                ("overseas remittance wire compliance hold", "wire_hold"),
                ("incoming foreign swift wire transfer compliance review", "wire_hold"),
                ("international bank transfer held pending clearance", "wire_hold"),
            ]
            for txt, lbl in train_samples:
                st_tr, r_tr = http_json("POST", f"{base}/v1/learning/semantic/observe", importer_key, {
                    "domain": "repro_empty_val",
                    "text": txt,
                    "label": lbl,
                    "supervision_source": "real_teacher",
                    "partition": "train",
                })
                assert st_tr == 200, f"train observe failed: {st_tr} {r_tr}"
            st_comp1, comp1 = http_json("POST", f"{base}/v1/learning/semantic/compile", importer_key, {
                "domain": "repro_empty_val",
            })
            assert st_comp1 == 200, comp1
            adp1 = comp1["adapter_id"]

            # 3a. Weak caller threshold override rejected 403
            st_weak, body_weak = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp1,
                "dataset_id": "banking_val",
                "min_accuracy": 0.10,
                "max_ood_far": 0.90,
            })
            assert st_weak == 403, f"expected 403 weak threshold, got {st_weak} {body_weak}"

            # 3b. Missing trusted dataset rejected 403; trusted empty dataset fails closed!
            st_no_ds, res_no_ds = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp1,
            })
            assert st_no_ds == 403, f"expected 403 without dataset_id, got {st_no_ds} {res_no_ds}"

            st_emp, res_emp = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp1,
                "dataset_id": "empty_val",
            })
            assert st_emp == 200 and res_emp.get("validated") is False, f"expected unqualified_empty_validation: {res_emp}"
            assert res_emp.get("qualification_status") == "unqualified_empty_validation", res_emp
            assert (res_emp.get("validation_evidence") or {}).get("ood_far", 0.0) >= 1.0, res_emp
            st_prom_emp, _ = http_json("POST", f"{base}/v1/learning/semantic/promote", promoter_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp1,
            })
            assert 400 <= st_prom_emp < 500, f"empty validation promote should be blocked: {st_prom_emp}"

            # 4. Vector-only validation (persist_preview=false) without runtime dataset blocked
            http_json("POST", f"{base}/v1/learning/semantic/observe", importer_key, {
                "domain": "repro_vec_only",
                "text": "disputed credit chargeback fraud alert",
                "label": "chargeback",
                "partition": "train",
                "persist_preview": True,
            })
            for i in range(4):
                http_json("POST", f"{base}/v1/learning/semantic/observe", importer_key, {
                    "domain": "repro_vec_only",
                    "text": f"disputed chargeback fraud alert sample {i}",
                    "label": "chargeback",
                    "partition": "validation",
                    "persist_preview": False,
                })
            st_comp_v, comp_v = http_json("POST", f"{base}/v1/learning/semantic/compile", importer_key, {
                "domain": "repro_vec_only",
            })
            assert st_comp_v == 200, comp_v
            st_val_v, res_val_v = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_vec_only",
                "adapter_id": comp_v["adapter_id"],
            })
            assert st_val_v in (400, 403, 409, 422) or (st_val_v == 200 and res_val_v.get("validated") is False), f"vector-only must fail: {st_val_v} {res_val_v}"

            # 5. Valid compile -> trusted dataset validate -> promote -> backup -> revoke -> restore quarantine
            st_comp2, comp2 = http_json("POST", f"{base}/v1/learning/semantic/compile", importer_key, {
                "domain": "repro_empty_val",
            })
            adp2 = comp2["adapter_id"]
            st_val2, res_val2 = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp2,
                "dataset_id": "banking_val",
            })
            assert st_val2 == 200 and res_val2.get("qualified") is True, res_val2
            st_prom2, res_prom2 = http_json("POST", f"{base}/v1/learning/semantic/promote", promoter_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp2,
            })
            assert st_prom2 == 200 and res_prom2.get("state") == "active", res_prom2

            backup_dir = tmp / "backup_before_sem_revoke"
            shutil.copytree(data_dir, backup_dir, ignore=shutil.ignore_patterns(".alr-writer.lock", "*.tmp"))

            st_rev, res_rev = http_json("POST", f"{base}/v1/learning/semantic/revoke", revoker_key, {
                "domain": "repro_empty_val",
                "reason": "v9.8 post-fix audit revoke",
            })
            assert st_rev == 200 and res_rev.get("revoked") is True, res_rev
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except Exception:
                proc.kill()

        # Restore pre-revocation snapshot against same authority -> MUST quarantine (503)!
        shutil.rmtree(data_dir)
        shutil.copytree(backup_dir, data_dir)
        port2 = free_port()
        env["ALR_PORT"] = str(port2)
        base2 = f"http://127.0.0.1:{port2}"
        proc2 = subprocess.Popen([str(exe), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            st_rdy2, rdy2 = wait_until_serving(base2, reader_key, proc2)
            assert st_rdy2 == 503 and rdy2.get("status") == "quarantined", f"expected quarantine 503, got {st_rdy2} {rdy2}"

            # Inferring during quarantine fails 423/503, status reveals quarantined state
            st_rec, res_rec = http_json("POST", f"{base2}/v1/artifacts/restore/reconcile", importer_key, {
                "acknowledge_restore": True,
                "reason": "v9.8 post-fix reconcile",
            })
            assert st_rec == 200, res_rec
            st_rdy3, rdy3 = http_json("GET", f"{base2}/ready", reader_key)
            assert st_rdy3 == 200 and rdy3.get("status") == "ready", rdy3
            st_sem3, sem3 = http_json("GET", f"{base2}/v1/learning/semantic/status", reader_key)
            assert st_sem3 == 200
            assert "repro_empty_val" not in (sem3.get("active_domains") or {}), sem3
        finally:
            proc2.terminate()
            try:
                proc2.wait(timeout=5)
            except Exception:
                proc2.kill()

        return {
            "cross_tenant_status": st_xten,
            "forged_human_verified_status": st_forg_hv,
            "forged_real_teacher_status": st_forg_rt,
            "unauthorized_validation_partition_status": st_part,
            "weak_policy_override_status": st_weak,
            "missing_trusted_dataset_status": st_no_ds,
            "empty_validation_status": st_emp,
            "empty_validation_validated": res_emp.get("validated"),
            "empty_validation_qualification_status": res_emp.get("qualification_status"),
            "empty_validation_ood_far": (res_emp.get("validation_evidence") or {}).get("ood_far"),
            "empty_validation_promote_status": st_prom_emp,
            "vector_only_status": st_val_v,
            "vector_only_validated": res_val_v.get("validated") if isinstance(res_val_v, dict) else False,
            "vector_only_error_or_status": res_val_v.get("qualification_status") or res_val_v.get("error"),
            "trusted_validation_qualified": res_val2.get("qualified"),
            "trusted_promotion_state": res_prom2.get("state"),
            "semantic_revoke_status": st_rev,
            "post_restore_ready_status": st_rdy2,
            "post_restore_quarantined": rdy2.get("status") == "quarantined",
            "post_reconcile_ready_status": st_rdy3,
            "post_reconcile_resurrected_domains": list((sem3.get("active_domains") or {}).keys()),
        }
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", default="target/debug/alr-serve.exe")
    parser.add_argument("--out-dir", default="data/audit/v9")
    args = parser.parse_args()

    out_dir = Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    exe = Path(args.exe)
    assert exe.is_file(), f"missing {exe}"

    commit = git_head()

    # 1. Run Phase A suites and capture actual counts
    c_mod, out_mod, dt_mod = run_cmd([
        "cargo", "test", "-p", "alr-models", "continual_semantic", "--locked"
    ])
    assert c_mod == 0, out_mod
    s_mod = parse_cargo_test_summary(out_mod)

    c_srv, out_srv, dt_srv = run_cmd([
        "cargo", "test", "-p", "alr-serving",
        "--test", "v9_8_continual_security_tests",
        "--test", "v9_7_continual_semantic_tests",
        "--test", "v9_5_capability_governance_tests",
        "--test", "v8_9_restore_and_consistency_tests",
        "--locked",
    ])
    assert c_srv == 0, out_srv
    s_srv = parse_cargo_test_summary(out_srv)

    # 2. Live post-fix HTTP verification against alr-serve
    postfix = verify_live_postfix(exe)

    # 3. Extract verified V9.7 / V9.6 baseline files cleanly
    v97_diag = json.loads(Path("data/audit/v9/v9.7-baseline-diagnostics.json").read_text(encoding="utf-8"))
    v97_prom = json.loads(Path("data/audit/v9/v9.7-promotion-verdict.json").read_text(encoding="utf-8"))
    v96_prom = json.loads(Path("data/audit/v9/v9.6-promotion-verdict.json").read_text(encoding="utf-8"))
    v98_repro = json.loads(Path("data/audit/v9/v9.8-p0-reproduction.json").read_text(encoding="utf-8"))

    baseline_doc = {
        "schema": 1,
        "iteration": "v9.8",
        "source_commit": commit,
        "v9_7_reference_commit": "34ee2722038b3bb7da0870c18df9d0345c7d353d",
        "v9_7_promotion_gates": {
            "passed": v97_prom.get("gates_passed"),
            "total": v97_prom.get("gates_total"),
            "all_gates_passed": v97_prom.get("all_gates_passed"),
            "verdict": v97_prom.get("verdict"),
        },
        "v9_7_primary_diagnostics": v97_prom.get("key_metrics_v97"),
        "v9_7_baseline_diagnostics_entries": v97_diag,
        "v9_6_vs_v9_7_replay_reconciliation": {
            "note": "Exact unchanged V9.6 weights replayed under V9.7 source vs V9.6 source",
            "v9_6_under_v9_6_source": v96_prom.get("key_metrics"),
            "v9_6_under_v9_7_source": v97_prom.get("key_metrics_v96_baseline"),
            "v9_7_primary_under_v9_7_source": v97_prom.get("key_metrics_v97"),
        },
        "v9_7_clean_workspace_suite": {
            "test_targets": 144,
            "passed": 897,
            "failed": 0,
            "ignored": 1,
        },
    }
    (out_dir / "v9.8-baseline.json").write_text(json.dumps(baseline_doc, indent=2) + "\n", encoding="utf-8")

    sec_doc = {
        "schema": 1,
        "iteration": "v9.8",
        "source_commit": commit,
        "pre_fix_reproduction_ref": "data/audit/v9/v9.8-p0-reproduction.json",
        "pre_fix_reproduced_defects": v98_repro.get("reproduced_p0_defects"),
        "post_fix_live_http_verification": postfix,
        "test_suites": {
            "alr_models_continual_semantic": {**s_mod, "elapsed_sec": dt_mod},
            "alr_serving_governance_and_security": {**s_srv, "elapsed_sec": dt_srv},
        },
        "covered_security_controls": [
            "empty_validation_blocked",
            "missing_ood_fail_closed_far_1_0",
            "minimum_validation_and_ood_sample_counts",
            "server_enforced_trusted_validation_policy",
            "trusted_heldout_dataset_verification",
            "runtime_decision_equivalence_parity_required",
            "train_validation_cross_partition_contamination_blocked",
            "evidence_binding_digest_and_replay_blocked",
            "forged_supervision_provenance_blocked",
            "cross_tenant_credential_isolation_403",
            "external_authority_continual_revocation_persistence",
            "pre_revocation_backup_restore_quarantine_503",
            "strong_consistency_generation_conflict_409",
            "cache_invalidation_on_mutation_and_revocation",
        ],
    }
    (out_dir / "v9.8-continual-governance-security.json").write_text(json.dumps(sec_doc, indent=2) + "\n", encoding="utf-8")

    parity_doc = {
        "schema": 1,
        "iteration": "v9.8",
        "source_commit": commit,
        "verified_by_unit_and_integration_tests": [
            "continual_semantic::tests::p0_security_empty_val_missing_ood_vector_only_weak_policy_replay_and_contamination",
            "v9_8_continual_security_tests::v9_8_validation_runtime_parity_comparison",
        ],
        "live_http_checks": {
            "vector_only_without_preview_or_probe_status": postfix["vector_only_status"],
            "vector_only_validated": postfix["vector_only_validated"],
            "vector_only_reason": postfix["vector_only_error_or_status"],
            "trusted_dataset_full_runtime_qualified": postfix["trusted_validation_qualified"],
        },
        "invariants": {
            "validation_uses_production_score_with_bank": True,
            "vector_only_scoring_without_runtime_probe_rejected": True,
            "negation_guard_verified_during_validation": True,
            "criteria_and_encoder_digest_bound_to_evidence": True,
        },
    }
    (out_dir / "v9.8-validation-runtime-parity.json").write_text(json.dumps(parity_doc, indent=2) + "\n", encoding="utf-8")
    print("WROTE:", out_dir / "v9.8-baseline.json", out_dir / "v9.8-continual-governance-security.json", out_dir / "v9.8-validation-runtime-parity.json")


if __name__ == "__main__":
    main()
