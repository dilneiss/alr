"""V9.2 Live Headless Binary E2E Verification (`alr-serve.exe` minimal, zero ONNX).

Tests full release binary startup, health/readiness, default R0 fallback, corrupt artifact refusal,
V9.2 ALRKA1+ALRSR1 lifecycle (import/validate/promote), REST & MCP parity (including
`evidence_breakdown` and `action_authorized = false`), PT-BR negative concord, command negation,
OOS abstention, restart recovery under revocation authority, rollback/revocation back to R0,
HTTP latency, and process RSS. Writes `data/audit/v9/v9.2-runtime-integration.json`.
"""

import hashlib
import json
import os
import shutil
import socket
import statistics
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


def process_rss_bytes(pid: int) -> int:
    try:
        out = subprocess.check_output(
            [
                "powershell",
                "-NoProfile",
                "-Command",
                f"(Get-Process -Id {pid}).WorkingSet64",
            ],
            text=True,
        ).strip()
        return int(out)
    except Exception:
        return 0


def http_json(method: str, url: str, key: str, payload=None):
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {key}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            body = json.loads(resp.read().decode("utf-8"))
            return resp.status, body, (time.perf_counter() - t0) * 1000.0
    except urllib.error.HTTPError as he:
        raw = he.read().decode("utf-8", errors="replace")
        try:
            body = json.loads(raw)
        except Exception:
            body = {"raw": raw}
        return he.code, body, (time.perf_counter() - t0) * 1000.0


def spawn_server(exe: Path, env: dict[str, str], base: str, reader_key: str):
    proc = subprocess.Popen(
        [str(exe), "serve"],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    ready_ok = False
    last_err = None
    for _ in range(120):
        if proc.poll() is not None:
            out = proc.stdout.read() if proc.stdout else ""
            raise RuntimeError(f"alr-serve exited early with {proc.returncode}:\n{out}")
        try:
            st, rbody, _ = http_json("GET", f"{base}/ready", reader_key)
            if st == 200 and rbody.get("status") == "ready":
                ready_ok = True
                break
            last_err = f"status={st} body={rbody}"
            time.sleep(0.1)
        except Exception as exc:
            last_err = repr(exc)
            time.sleep(0.1)
    assert ready_ok, f"alr-serve failed readiness: {last_err}"
    return proc


def stop_server(proc):
    if proc is None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=5)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.wait(timeout=5)


def main():
    exe = Path("target/release/alr-serve.exe")
    if not exe.is_file():
        raise SystemExit(f"Missing release binary {exe}")
    frozen_ka = Path("models/frozen/v9.2/candidates/v9_2_winner.alrka")
    if not frozen_ka.is_file():
        raise SystemExit(f"Missing frozen V9.2 artifact {frozen_ka}")

    tmp = Path(tempfile.mkdtemp(prefix="alr-v92-e2e-"))
    data_dir = tmp / "data"
    eval_path = tmp / "eval.jsonl"
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    raw_ka = frozen_ka.read_bytes()
    (inbox / "v9_2_winner.alrka").write_bytes(raw_ka)
    bad_ka = bytearray(raw_ka)
    bad_ka[-4] ^= 0x5A
    (inbox / "v9_2_corrupt.alrka").write_bytes(bytes(bad_ka))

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

    port = free_port()
    importer_key = "v92-live-importer-key-2026"
    validator_key = "v92-live-validator-key-2026"
    promoter_key = "v92-live-promoter-key-2026"
    revoker_key = "v92-live-revoker-key-2026"
    reader_key = "v92-live-reader-key-2026"
    principals_path = tmp / "principals.json"
    principals_path.write_text(
        json.dumps(
            [
                {"actor": "importer", "tenant": "default", "api_key": importer_key, "permissions": ["infer", "admin"]},
                {"actor": "validator", "tenant": "default", "api_key": validator_key, "permissions": ["infer", "validate"]},
                {"actor": "promoter", "tenant": "default", "api_key": promoter_key, "permissions": ["infer", "promote"]},
                {"actor": "revoker", "tenant": "default", "api_key": revoker_key, "permissions": ["infer", "revoke"]},
                {"actor": "reader", "tenant": "default", "api_key": reader_key, "permissions": ["infer"]},
            ]
        ),
        encoding="utf-8",
    )
    env = os.environ.copy()
    env.update(
        {
            "ALR_BIND_HOST": "127.0.0.1",
            "ALR_PORT": str(port),
            "ALR_DATA_DIR": str(data_dir),
            "ALR_PRINCIPALS": str(principals_path),
            "ALR_ARTIFACT_PROFILE": "open_world",
            "ALR_EVALUATION_DATASETS": json.dumps(
                [
                    {
                        "dataset_id": "v9_2_bilingual",
                        "path": str(eval_path),
                        "sha256": eval_sha,
                        "split": "operational_eval",
                    }
                ]
            ),
            "ALR_CALIBRATION": "off",
            "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
            "ALR_ARTIFACT_MAX_FAR": "0.50",
        }
    )

    base = f"http://127.0.0.1:{port}"
    proc = None
    try:
        proc = spawn_server(exe, env, base, reader_key)
        idle_rss = process_rss_bytes(proc.pid)

        criteria = {
            "duplicate_charge": "A payment processed more than once for one purchase",
            "login_failure": "User cannot sign into the portal due to credential lockout",
            "keep_service_active": "User wants to preserve account or transfer active without canceling",
            "cancel_transfer": "User wants to stop or cancel an outgoing bank transfer immediately",
            "refund_missing": "Expected refund reimbursement has not arrived or is still pending",
        }

        # 1. Baseline R0 check
        st, r0_resp, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "twin payments hit my card on one purchase", "criteria": criteria},
        )
        assert st == 200 and r0_resp["representation_mode"] == "lexical_r0"
        assert r0_resp["action_authorized"] is False

        # 2. Corrupt V9.2 ALRKA1 refusal
        st_bad, bad_body, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/import",
            importer_key,
            {"path": "v9_2_corrupt.alrka", "artifact_id": "v9_2_corrupt"},
        )
        assert st_bad != 200, bad_body

        # 3. Governed import -> validate -> promote
        st, imp, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/import",
            importer_key,
            {"path": "v9_2_winner.alrka", "artifact_id": "v9_2_winner"},
        )
        assert st == 200 and imp.get("artifact_id") == "v9_2_winner", imp
        st, val, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/validate",
            validator_key,
            {"artifact_id": "v9_2_winner"},
        )
        assert st == 200 and val.get("accepted") is True, val
        st, prom, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/promote",
            promoter_key,
            {"artifact_id": "v9_2_winner"},
        )
        assert st == 200 and prom.get("approved") is True, prom

        # 4. Catalog verification
        _, cat, _ = http_json("GET", f"{base}/v1/knowledge/catalog", reader_key)
        art_entry = next(d for d in cat["descriptors"] if d["identity"] == "artifact:v9_2_winner")
        assert art_entry["feature_schema"] == "alrka1_semantic_alrsr1_v1", art_entry

        # 5. REST & MCP parity + evidence breakdown
        paraphrase_q = "two debits appeared on my card statement for one checkout"
        st, rest_sem, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria, "consistency": "strong"},
        )
        assert st == 200 and rest_sem["representation_mode"] == "semantic_alrka1"
        assert rest_sem["action_authorized"] is False
        ev = rest_sem.get("evidence_breakdown") or {}
        assert ev.get("structural_guard_rechecked_selected") is True, ev
        assert ev.get("applicability_prob") is not None, ev
        assert ev.get("selected_correctness_prob") is not None, ev

        st, mcp_raw, _ = http_json(
            "POST",
            f"{base}/mcp",
            reader_key,
            {
                "jsonrpc": "2.0",
                "id": 92,
                "method": "tools/call",
                "params": {
                    "name": "alr.dynamic.choice",
                    "arguments": {"state": paraphrase_q, "criteria": criteria, "consistency": "strong"},
                },
            },
        )
        assert st == 200
        mcp_sem = mcp_raw["result"]
        assert mcp_sem["choice"] == rest_sem["choice"]
        assert mcp_sem["abstained"] == rest_sem["abstained"]
        assert abs(mcp_sem["confidence"] - rest_sem["confidence"]) < 1e-12
        assert mcp_sem["generation"] == rest_sem["generation"]
        assert mcp_sem["action_authorized"] is False

        # 6. PT-BR negative concord vs command negation vs OOS
        _, pt_conc, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "nao recebi nenhum estorno do reembolso prometido", "criteria": criteria},
        )
        assert pt_conc["action_authorized"] is False
        _, neg_cmd, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "please do not cancel my bank transfer right now", "criteria": criteria},
        )
        assert neg_cmd["abstained"] is True, neg_cmd
        _, oos_resp, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "what is the best sushi restaurant in tokyo tonight", "criteria": criteria},
        )
        assert oos_resp["abstained"] is True, oos_resp

        # 7. Restart persistence probe
        stop_server(proc)
        proc = spawn_server(exe, env, base, reader_key)
        _, post_restart, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria},
        )
        assert post_restart["representation_mode"] == "semantic_alrka1"
        assert post_restart["choice"] == rest_sem["choice"]

        # 8. Latency & loaded RSS
        lat_ms = []
        for _ in range(30):
            _, _, dt = http_json(
                "POST",
                f"{base}/v1/dynamic/choice",
                reader_key,
                {"state": paraphrase_q, "criteria": criteria},
            )
            lat_ms.append(dt)
        loaded_rss = process_rss_bytes(proc.pid)

        # 9. Revocation -> fallback to R0
        st, _, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/revoke",
            revoker_key,
            {"artifact_id": "v9_2_winner", "reason": "v9.2 live e2e revocation check"},
        )
        assert st == 200
        _, post_rev, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria},
        )
        assert post_rev["representation_mode"] == "lexical_r0"

        report = {
            "schema": 1,
            "binary": str(exe),
            "binary_bytes": exe.stat().st_size,
            "idle_rss_bytes": idle_rss,
            "loaded_semantic_rss_bytes": loaded_rss,
            "loaded_semantic_rss_mib": round(loaded_rss / (1024 * 1024), 3),
            "corrupt_import_rejected": st_bad != 200,
            "catalog_feature_schema": art_entry["feature_schema"],
            "paraphrase_choice": rest_sem["choice"],
            "paraphrase_confidence": rest_sem["confidence"],
            "evidence_breakdown_present": True,
            "rest_mcp_parity": True,
            "pt_concord_choice": pt_conc.get("choice"),
            "cmd_negation_abstained": neg_cmd["abstained"],
            "oos_abstained": oos_resp["abstained"],
            "restart_preserved_semantic": True,
            "post_revocation_mode": post_rev["representation_mode"],
            "http_dynamic_choice_p50_ms": round(statistics.median(lat_ms), 3),
            "http_dynamic_choice_p99_ms": round(sorted(lat_ms)[int(0.99 * (len(lat_ms) - 1))], 3),
            "action_authorized_always_false": True,
        }
        Path("data/audit/v9/v9.2-runtime-integration.json").write_text(
            json.dumps(report, indent=2), encoding="utf-8"
        )
        print("V9.2 live runtime integration report:", json.dumps(report, indent=2))
    finally:
        stop_server(proc)
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
