"""V9.3 Live Headless Binary E2E Verification & Resource Profiling (`alr-serve.exe` minimal, zero ONNX).

Verifies:
1. Health / readiness and preserved pre-promotion defaults (`evidence_v87` Noul, `lexical_r0` Choice).
2. Corrupt V9.3 `ALRKA1` (`repr_version = 4`) rejection.
3. Governed import -> validate -> promote lifecycle and catalog descriptor (`alrka1_semantic_alrsr1_v1`).
4. Live `/v1/dynamic/noul` across all 4 states (`TRUE`, `FALSE`, `CONFLICTING_EVIDENCE`, `UNKNOWN`),
   bilingual EN / PT-BR negative concord, correction supersession, entity mismatch, and `strong` consistency.
5. Task-conditioned `/v1/dynamic/choice` routing (`OpenWorldIntent`, `LexicalTrust`, `PropositionEntailment`)
   and missing-candidate / command-negation abstention.
6. Exact REST and MCP (`alr.dynamic.noul`, `alr.dynamic.choice`) parity with `action_authorized = false` everywhere.
7. Server restart state preservation and revocation fallback back to preserved defaults.
8. Minimal binary size, `onnxruntime` import check (`links_ort = false`), idle & loaded RSS,
   and keep-alive + per-request HTTP latency (p50/p99) for Noul and Choice (3 / 5 / 15 candidates).

Writes `data/audit/v9/v9.3-runtime-integration.json` and `data/audit/v9/v9.3-runtime-profiles.json`.
"""

import argparse
import hashlib
import http.client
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


def check_links_onnxruntime(exe: Path) -> bool:
    """Check if binary imports onnxruntime in its PE import table / strings."""
    try:
        raw = exe.read_bytes()
        return b"onnxruntime.dll" in raw.lower()
    except Exception:
        return False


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


def keepalive_bench(host: str, port: int, path: str, key: str, payload: dict, n: int = 40):
    conn = http.client.HTTPConnection(host, port, timeout=10)
    raw = json.dumps(payload).encode("utf-8")
    headers = {
        "Authorization": f"Bearer {key}",
        "Content-Type": "application/json",
        "Connection": "keep-alive",
    }
    lat_ms = []
    try:
        for _ in range(n):
            t0 = time.perf_counter()
            conn.request("POST", path, body=raw, headers=headers)
            resp = conn.getresponse()
            _ = resp.read()
            assert resp.status == 200, f"{path} keepalive failed: {resp.status}"
            lat_ms.append((time.perf_counter() - t0) * 1000.0)
    finally:
        conn.close()
    s = sorted(lat_ms)
    return {
        "n": n,
        "p50_ms": round(statistics.median(s), 3),
        "p95_ms": round(s[min(len(s) - 1, int(0.95 * (len(s) - 1)))], 3),
        "p99_ms": round(s[min(len(s) - 1, int(0.99 * (len(s) - 1)))], 3),
    }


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
    parser = argparse.ArgumentParser(description="V9.3 live runtime E2E verification")
    parser.add_argument("--exe", default="target/release/alr-serve.exe")
    parser.add_argument("--alrka", default="models/frozen/v9.3/candidates/v9_3_winner.alrka")
    parser.add_argument("--semantic-exe", default="target/release-semantic/alr-serve.exe")
    parser.add_argument("--cli-exe", default="target/release/alr.exe")
    args = parser.parse_args()

    exe = Path(args.exe)
    if not exe.is_file():
        raise SystemExit(f"Missing release binary {exe}")
    frozen_ka = Path(args.alrka)
    if not frozen_ka.is_file():
        raise SystemExit(f"Missing frozen V9.3 artifact {frozen_ka}")

    links_ort = check_links_onnxruntime(exe)
    assert not links_ort, f"Minimal executable {exe} unexpectedly references onnxruntime.dll"

    tmp = Path(tempfile.mkdtemp(prefix="alr-v93-e2e-"))
    data_dir = tmp / "data"
    eval_path = tmp / "eval.jsonl"
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    raw_ka = frozen_ka.read_bytes()
    (inbox / "v9_3_winner.alrka").write_bytes(raw_ka)
    bad_ka = bytearray(raw_ka)
    bad_ka[-7] ^= 0x5A
    (inbox / "v9_3_corrupt.alrka").write_bytes(bytes(bad_ka))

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
    importer_key = "v93-live-importer-key-2026"
    validator_key = "v93-live-validator-key-2026"
    promoter_key = "v93-live-promoter-key-2026"
    revoker_key = "v93-live-revoker-key-2026"
    reader_key = "v93-live-reader-key-2026"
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
                        "dataset_id": "v9_3_bilingual",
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
    checks = []
    try:
        proc = spawn_server(exe, env, base, reader_key)
        idle_rss = process_rss_bytes(proc.pid)

        criteria_5 = {
            "duplicate_charge": "A payment processed more than once for one purchase",
            "login_failure": "User cannot sign into the portal due to credential lockout",
            "keep_service_active": "User wants to preserve account or transfer active without canceling",
            "cancel_transfer": "User wants to stop or cancel an outgoing bank transfer immediately",
            "refund_missing": "Expected refund reimbursement has not arrived or is still pending",
        }
        criteria_3 = {
            k: criteria_5[k]
            for k in ["duplicate_charge", "login_failure", "cancel_transfer"]
        }
        criteria_15 = dict(criteria_5)
        for idx in range(10):
            criteria_15[f"policy_topic_{idx}"] = f"Support inquiry topic {idx} concerning account statements and limits"

        # 1. Pre-promotion defaults
        st, r0_c, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "two debits appeared after single checkout", "criteria": criteria_5},
        )
        assert st == 200 and r0_c["representation_mode"] == "lexical_r0" and r0_c["action_authorized"] is False
        st, r0_n, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/noul",
            reader_key,
            {"state": "The card is blocked now.", "proposition": "The card is blocked"},
        )
        assert st == 200 and r0_n["representation_mode"] == "evidence_v87" and r0_n["action_authorized"] is False
        assert r0_n.get("v93_reasoning") is None
        checks.append("default_preserved_before_promote")

        # 2. Corrupt ALRKA1 refusal
        st_bad, bad_body, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/import",
            importer_key,
            {"path": "v9_3_corrupt.alrka", "artifact_id": "v9_3_corrupt"},
        )
        assert st_bad != 200, bad_body
        checks.append("corrupt_artifact_rejected")

        # 3. Governed import -> validate -> promote
        st, imp, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/import",
            importer_key,
            {"path": "v9_3_winner.alrka", "artifact_id": "v9_3_winner"},
        )
        assert st == 200 and imp.get("artifact_id") == "v9_3_winner", imp
        st, val, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/validate",
            validator_key,
            {"artifact_id": "v9_3_winner"},
        )
        assert st == 200 and val.get("accepted") is True, val
        st, prom, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/promote",
            promoter_key,
            {"artifact_id": "v9_3_winner"},
        )
        assert st == 200 and prom.get("approved") is True, prom
        checks.append("governed_import_validate_promote")

        # 4. Catalog descriptor
        _, cat, _ = http_json("GET", f"{base}/v1/knowledge/catalog", reader_key)
        art_entry = next(d for d in cat["descriptors"] if d["identity"] == "artifact:v9_3_winner")
        assert art_entry["feature_schema"] == "alrka1_semantic_alrsr1_v1", art_entry
        checks.append("catalog_feature_schema_verified")

        # 5. Live 4-state Noul checks + REST/MCP parity
        noul_cases = [
            ("true_factual", "Payment settled cleanly and receipt issued.", "The payment settled", "TRUE"),
            ("false_pt_concord", "O cliente nao assinou o contrato nem confirmou a entrega.", "O cliente assinou o contrato", "FALSE"),
            ("true_correction", "Initial status pending. Correction: invoice was approved.", "The invoice was approved", "TRUE"),
            ("conflict_sources", "Billing log states invoice was paid. Audit check shows invoice is not paid.", "The invoice was paid", "CONFLICTING_EVIDENCE"),
            ("unknown_conditional", "If compliance approves tomorrow, limits may increase.", "Limits increased", "UNKNOWN"),
            ("unknown_entity", "Ticket #9901 was escalated cleanly.", "Order #1024 was escalated", "UNKNOWN"),
            ("true_quantity_units", "Package weighed 2 kg at warehouse.", "Package exceeds 1500 g", "TRUE"),
        ]
        noul_lat_ms = []
        noul_results = {}
        for name, state_txt, prop_txt, want in noul_cases:
            st_r, rn, dt = http_json(
                "POST",
                f"{base}/v1/dynamic/noul",
                reader_key,
                {"state": state_txt, "proposition": prop_txt, "consistency": "strong"},
            )
            noul_lat_ms.append(dt)
            assert st_r == 200, (name, rn)
            assert rn["representation_mode"] == "semantic_alrka1", (name, rn)
            assert rn["strategy"] == "v93_semantic_reasoning", (name, rn)
            assert rn["decision_state"] == want, (name, rn)
            assert rn["action_authorized"] is False, (name, rn)
            assert rn["consistency"] == "strong", (name, rn)
            vr = rn.get("v93_reasoning") or {}
            assert vr.get("action_authorized") is False, vr
            assert isinstance(vr.get("relation_probs"), list) and len(vr["relation_probs"]) == 3, vr

            st_m, mcp_raw, _ = http_json(
                "POST",
                f"{base}/mcp",
                reader_key,
                {
                    "jsonrpc": "2.0",
                    "id": 930,
                    "method": "tools/call",
                    "params": {
                        "name": "alr.dynamic.noul",
                        "arguments": {"state": state_txt, "proposition": prop_txt, "consistency": "strong"},
                    },
                },
            )
            assert st_m == 200
            mn = mcp_raw["result"]
            assert mn["decision_state"] == rn["decision_state"]
            assert mn["representation_mode"] == "semantic_alrka1"
            assert mn["generation"] == rn["generation"]
            assert mn["action_authorized"] is False
            assert mn["v93_reasoning"]["relation"] == vr["relation"]
            noul_results[name] = {
                "decision_state": rn["decision_state"],
                "relation": vr["relation"],
                "confidence": vr["confidence"],
                "conservative_state": vr["conservative"]["state"],
            }
            checks.append(f"noul_{name}_rest_mcp_parity")

        # 6. Live Choice checks + REST/MCP parity + abstention
        paraphrase_q = "two debits appeared on my card statement for one checkout"
        st, rest_sem, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria_5, "consistency": "strong"},
        )
        assert st == 200 and rest_sem["representation_mode"] == "semantic_alrka1"
        assert rest_sem["action_authorized"] is False
        st, mcp_choice_raw, _ = http_json(
            "POST",
            f"{base}/mcp",
            reader_key,
            {
                "jsonrpc": "2.0",
                "id": 931,
                "method": "tools/call",
                "params": {
                    "name": "alr.dynamic.choice",
                    "arguments": {"state": paraphrase_q, "criteria": criteria_5, "consistency": "strong"},
                },
            },
        )
        assert st == 200
        mc = mcp_choice_raw["result"]
        assert mc["choice"] == rest_sem["choice"]
        assert mc["abstained"] == rest_sem["abstained"]
        assert mc["generation"] == rest_sem["generation"]
        assert mc["action_authorized"] is False
        checks.append("choice_rest_mcp_parity")

        _, neg_cmd, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "please do not cancel my bank transfer right now", "criteria": criteria_5},
        )
        assert neg_cmd["abstained"] is True and neg_cmd["action_authorized"] is False, neg_cmd
        _, oos_resp, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "what is the best sushi restaurant in tokyo tonight", "criteria": criteria_5},
        )
        assert oos_resp["abstained"] is True and oos_resp["action_authorized"] is False, oos_resp
        checks.extend(["cmd_negation_abstained", "oos_abstained"])

        # 7. Restart persistence
        stop_server(proc)
        proc = spawn_server(exe, env, base, reader_key)
        _, post_restart_noul, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/noul",
            reader_key,
            {"state": "Payment settled cleanly and receipt issued.", "proposition": "The payment settled"},
        )
        assert post_restart_noul["representation_mode"] == "semantic_alrka1"
        assert post_restart_noul["decision_state"] == "TRUE"
        checks.append("restart_preserved_semantic")

        # 8. Resource & Latency Profiles
        loaded_rss = process_rss_bytes(proc.pid)
        ka_noul = keepalive_bench(
            "127.0.0.1",
            port,
            "/v1/dynamic/noul",
            reader_key,
            {"state": "Billing log states invoice was paid. Audit check shows invoice is not paid.", "proposition": "The invoice was paid"},
            n=40,
        )
        ka_choice_3 = keepalive_bench(
            "127.0.0.1",
            port,
            "/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria_3},
            n=40,
        )
        ka_choice_5 = keepalive_bench(
            "127.0.0.1",
            port,
            "/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria_5},
            n=40,
        )
        ka_choice_15 = keepalive_bench(
            "127.0.0.1",
            port,
            "/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria_15},
            n=40,
        )

        # 9. Revocation -> clean fallback to preserved defaults
        st, _, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/revoke",
            revoker_key,
            {"artifact_id": "v9_3_winner", "reason": "v9.3 live e2e revocation check"},
        )
        assert st == 200
        _, post_rev_noul, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/noul",
            reader_key,
            {"state": "The card is blocked now.", "proposition": "The card is blocked"},
        )
        _, post_rev_choice, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria_5},
        )
        assert post_rev_noul["representation_mode"] == "evidence_v87"
        assert post_rev_choice["representation_mode"] == "lexical_r0"
        checks.append("revocation_fallback_to_preserved_defaults")

        sem_exe = Path(args.semantic_exe)
        cli_exe = Path(args.cli_exe)
        report = {
            "schema": 1,
            "checks_passed": len(checks),
            "checks": checks,
            "binary": str(exe),
            "binary_bytes": exe.stat().st_size,
            "binary_mib": round(exe.stat().st_size / (1024 * 1024), 3),
            "links_ort": links_ort,
            "idle_rss_bytes": idle_rss,
            "loaded_semantic_rss_bytes": loaded_rss,
            "loaded_semantic_rss_mib": round(loaded_rss / (1024 * 1024), 3),
            "catalog_feature_schema": art_entry["feature_schema"],
            "noul_cases": noul_results,
            "choice_paraphrase_label": rest_sem.get("choice"),
            "choice_confidence": rest_sem.get("confidence"),
            "post_revocation_noul_mode": post_rev_noul["representation_mode"],
            "post_revocation_choice_mode": post_rev_choice["representation_mode"],
            "action_authorized_always_false": True,
        }
        profiles = {
            "schema": 1,
            "minimal_alr_serve_bytes": exe.stat().st_size,
            "minimal_alr_serve_mib": round(exe.stat().st_size / (1024 * 1024), 3),
            "minimal_links_ort": links_ort,
            "semantic_alr_serve_bytes": sem_exe.stat().st_size if sem_exe.is_file() else None,
            "semantic_alr_serve_mib": round(sem_exe.stat().st_size / (1024 * 1024), 3) if sem_exe.is_file() else None,
            "alr_cli_bytes": cli_exe.stat().st_size if cli_exe.is_file() else None,
            "idle_rss_mib": round(idle_rss / (1024 * 1024), 3),
            "loaded_semantic_rss_mib": round(loaded_rss / (1024 * 1024), 3),
            "delta_rss_mib": round(max(0, loaded_rss - idle_rss) / (1024 * 1024), 3),
            "keepalive_noul_ms": ka_noul,
            "keepalive_choice_3cand_ms": ka_choice_3,
            "keepalive_choice_5cand_ms": ka_choice_5,
            "keepalive_choice_15cand_ms": ka_choice_15,
            "per_req_noul_p50_ms": round(statistics.median(noul_lat_ms), 3),
        }
        Path("data/audit/v9/v9.3-runtime-integration.json").write_text(
            json.dumps(report, indent=2), encoding="utf-8"
        )
        Path("data/audit/v9/v9.3-runtime-profiles.json").write_text(
            json.dumps(profiles, indent=2), encoding="utf-8"
        )
        print("V9.3 live runtime integration report:", json.dumps(report, indent=2))
        print("V9.3 runtime profiles:", json.dumps(profiles, indent=2))
    finally:
        stop_server(proc)
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
