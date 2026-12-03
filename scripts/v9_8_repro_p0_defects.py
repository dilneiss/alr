"""V9.8 Phase A Pre-Fix Live Defect Reproduction against unmodified V9.7 `alr-serve`.

Reproduces before Track A security and parity fixes:
1. Empty validation (`val_rows == []`, `heldout_ood == []`) passes validation
   (`validated=true`, `ood_far=0.0`) and promotes an adapter to `active`.
2. Caller-supplied weaker policy (`min_accuracy=0.0`, `max_ood_far=1.0`, custom
   arbitrary `criteria`) authorizes promotion via `/v1/learning/semantic/validate`.
3. Privacy mode (`persist_preview=false`) evaluates vector-only nearest centroid
   instead of the full production `score_with_bank` decision policy.
4. Forged `supervision_source` ("human_verified" claimed by a Learn-only caller)
   succeeds HTTP 200 instead of failing closed, and Learn callers can write into `partition=validation`.
5. Continual semantic revocations are not mirrored into external `RevocationGuard`
   authority, permitting pre-revocation backup resurrection without quarantine.
"""

import argparse
import hashlib
import json
import os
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


def http_json(method: str, url: str, key: str, payload=None):
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {key}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as he:
        raw = he.read().decode("utf-8", errors="replace")
        try:
            return he.code, json.loads(raw)
        except Exception:
            return he.code, {"raw": raw}


def wait_ready(base: str, reader_key: str, proc: subprocess.Popen):
    for _ in range(120):
        if proc.poll() is not None:
            out = proc.stdout.read() if proc.stdout else ""
            raise RuntimeError(f"alr-serve exited prematurely ({proc.returncode}): {out}")
        try:
            st, r = http_json("GET", f"{base}/ready", reader_key)
            if st == 200 and r.get("status") == "ready":
                return
        except Exception:
            pass
        time.sleep(0.1)
    raise RuntimeError("timed out waiting for /ready")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", default="target/debug/alr-serve.exe")
    parser.add_argument("--out", default="data/audit/v9/v9.8-p0-reproduction.json")
    args = parser.parse_args()

    exe = Path(args.exe)
    if not exe.is_file():
        exe = Path("target/release/alr-serve.exe")
    assert exe.is_file(), f"missing built alr-serve executable (checked {args.exe} and target/release/alr-serve.exe)"
    ka97 = Path("models/frozen/v9.7/candidates/v9_7_primary.alrka")
    assert ka97.is_file(), f"missing {ka97}"

    tmp = Path(tempfile.mkdtemp(prefix="alr-v98-repro-"))
    try:
        data_dir = tmp / "data"
        auth_dir = tmp / "authority"
        eval_path = tmp / "eval.jsonl"
        inbox = data_dir / "artifacts" / "inbox"
        inbox.mkdir(parents=True, exist_ok=True)
        auth_dir.mkdir(parents=True, exist_ok=True)
        (inbox / "v9_7_primary.alrka").write_bytes(ka97.read_bytes())

        lines = []
        for _ in range(60):
            lines.append(json.dumps({"text": "duplicate charge", "label": "in_scope", "is_oos": False}))
        for _ in range(60):
            lines.append(json.dumps({"text": "refund missing", "label": "alt_scope", "is_oos": False}))
        for i in range(60):
            lines.append(json.dumps({"text": f"weather forecast query {i}", "label": "oos", "is_oos": True}))
        eval_bytes = ("\n".join(lines) + "\n").encode("utf-8")
        eval_path.write_bytes(eval_bytes)
        eval_sha = hashlib.sha256(eval_bytes).hexdigest()

        importer_key = "v98-repro-importer-key-2026-0123456"
        learner_key = "v98-repro-learner-key-2026-01234567"
        validator_key = "v98-repro-validator-key-2026-012345"
        promoter_key = "v98-repro-promoter-key-2026-0123456"
        revoker_key = "v98-repro-revoker-key-2026-01234567"
        reader_key = "v98-repro-reader-key-2026-012345678"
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
            "ALR_EVALUATION_DATASETS": json.dumps([{
                "dataset_id": "v9_7_continual_and_transfer",
                "path": str(eval_path),
                "sha256": eval_sha,
                "split": "operational_eval",
            }]),
            "ALR_CALIBRATION": "off",
            "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
            "ALR_ARTIFACT_MAX_FAR": "0.50",
            "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
            "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
            "ALR_REVOCATION_AUTHORITY_ID": "v98-repro-auth",
            "ALR_REVOCATION_HMAC_KEY": "v98-repro-hmac-secret-key-0123456789",
        })

        base = f"http://127.0.0.1:{port}"
        proc = subprocess.Popen([str(exe), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            wait_ready(base, reader_key, proc)

            # Activate v9_7_primary artifact
            for ep, k, p in [
                ("/v1/artifacts/import", importer_key, {"path": "v9_7_primary.alrka", "artifact_id": "v9_7_primary"}),
                ("/v1/artifacts/validate", validator_key, {"artifact_id": "v9_7_primary"}),
                ("/v1/artifacts/promote", promoter_key, {"artifact_id": "v9_7_primary"}),
            ]:
                st_p, bp = http_json("POST", f"{base}{ep}", k, p)
                assert st_p == 200, f"{ep} failed: {st_p} {bp}"

            # 1. Ingest train-only items + forged supervision/partition claim
            st_forg, body_forg = http_json("POST", f"{base}/v1/learning/semantic/observe", learner_key, {
                "domain": "repro_empty_val",
                "text": "lock my stolen plastic credit card immediately",
                "label": "freeze_card",
                "supervision_source": "human_verified",
                "partition": "train",
            })
            http_json("POST", f"{base}/v1/learning/semantic/observe", importer_key, {
                "domain": "repro_empty_val",
                "text": "overseas remittance wire held at compliance desk",
                "label": "wire_hold",
                "supervision_source": "real_teacher",
                "partition": "train",
            })

            # Compile shadow candidate (0 validation items exist!)
            st_comp, comp = http_json("POST", f"{base}/v1/learning/semantic/compile", importer_key, {
                "domain": "repro_empty_val",
            })
            assert st_comp == 200, f"compile failed: {comp}"
            adp_id = comp["adapter_id"]

            # Defect 1 & 2: Empty validation + empty heldout_ood + min_accuracy=0.95 STILL passes!
            st_val, val_res = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp_id,
                "criteria": {
                    "freeze_card": "Freeze stolen physical card",
                    "wire_hold": "International wire compliance hold",
                },
                "heldout_ood": [],
                "min_accuracy": 0.95,
                "max_ood_far": 0.0,
            })
            st_prom, prom_res = http_json("POST", f"{base}/v1/learning/semantic/promote", promoter_key, {
                "domain": "repro_empty_val",
                "adapter_id": adp_id,
            })

            # Snapshot data_dir BEFORE semantic revocation (skip OS-locked writer lock files)
            backup_dir = tmp / "backup_before_sem_revoke"
            shutil.copytree(data_dir, backup_dir, ignore=shutil.ignore_patterns(".alr-writer.lock", "*.tmp"))

            # Revoke continual adapter
            st_rev, rev_res = http_json("POST", f"{base}/v1/learning/semantic/revoke", revoker_key, {
                "domain": "repro_empty_val",
                "reason": "repro audit revoke",
            })

            # Defect 3: Privacy mode (persist_preview=false) validation vs runtime
            http_json("POST", f"{base}/v1/learning/semantic/observe", importer_key, {
                "domain": "repro_vec_only",
                "text": "chargeback disputed transaction on visa",
                "label": "chargeback",
                "partition": "train",
                "persist_preview": True,
            })
            http_json("POST", f"{base}/v1/learning/semantic/observe", importer_key, {
                "domain": "repro_vec_only",
                "text": "disputed chargeback fraud transaction",
                "label": "chargeback",
                "partition": "validation",
                "persist_preview": False,
            })
            _, comp_v = http_json("POST", f"{base}/v1/learning/semantic/compile", importer_key, {
                "domain": "repro_vec_only",
            })
            _, val_v = http_json("POST", f"{base}/v1/learning/semantic/validate", validator_key, {
                "domain": "repro_vec_only",
                "adapter_id": comp_v["adapter_id"],
                "criteria": {
                    "chargeback": "Disputed fraudulent charge",
                    "fee_waiver": "Waive monthly maintenance fee",
                },
                "heldout_ood": [],
                "min_accuracy": 0.5,
                "max_ood_far": 0.0,
            })
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except Exception:
                proc.kill()

        # Defect 5 test: Restore backup_before_sem_revoke against the SAME authority_dir
        shutil.rmtree(data_dir)
        shutil.copytree(backup_dir, data_dir)
        port2 = free_port()
        env["ALR_PORT"] = str(port2)
        base2 = f"http://127.0.0.1:{port2}"
        proc2 = subprocess.Popen([str(exe), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        try:
            wait_ready(base2, reader_key, proc2)
            st_rdy2, rdy2 = http_json("GET", f"{base2}/ready", reader_key)
            st_sem2, sem2 = http_json("GET", f"{base2}/v1/learning/semantic/status", reader_key)
        finally:
            proc2.terminate()
            try:
                proc2.wait(timeout=5)
            except Exception:
                proc2.kill()

        report = {
            "schema": 1,
            "baseline_commit": "34ee2722038b3bb7da0870c18df9d0345c7d353d",
            "reproduced_p0_defects": {
                "empty_validation_approved": {
                    "validate_status": st_val,
                    "validated": val_res.get("validated"),
                    "state": val_res.get("state"),
                    "samples": (val_res.get("validation_evidence") or {}).get("samples"),
                    "ood_far": (val_res.get("validation_evidence") or {}).get("ood_far"),
                    "passed": (val_res.get("validation_evidence") or {}).get("passed"),
                    "promote_status": st_prom,
                    "promoted_state": prom_res.get("state"),
                },
                "forged_supervision_accepted_200": {
                    "observe_status": st_forg,
                    "claimed": "human_verified",
                    "granted": body_forg.get("supervision_source"),
                },
                "vector_only_bypassed_runtime": {
                    "samples": (val_v.get("validation_evidence") or {}).get("samples"),
                    "accuracy": (val_v.get("validation_evidence") or {}).get("accuracy"),
                    "ood_far": (val_v.get("validation_evidence") or {}).get("ood_far"),
                    "state": val_v.get("state"),
                },
                "semantic_revoke_status": st_rev,
                "revoked_response": rev_res,
                "restored_pre_revocation_backup_not_quarantined": {
                    "ready_status_after_restore": st_rdy2,
                    "ready_body": rdy2,
                    "restored_active_domains": list((sem2.get("active_domains") or {}).keys()),
                    "resurrected_adapter_id": ((sem2.get("active_domains") or {}).get("repro_empty_val") or {}).get("adapter_id"),
                },
            },
        }
        Path(args.out).parent.mkdir(parents=True, exist_ok=True)
        Path(args.out).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
        print(json.dumps(report, indent=2))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
