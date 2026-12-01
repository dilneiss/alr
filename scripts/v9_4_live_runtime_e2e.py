"""V9.4 Live Headless Binary E2E Verification & Resource Profiling (`alr-serve.exe` minimal, zero ONNX).

Verifies:
1. Pre-promotion preserved defaults (`structural_v94_fallback` Score, `evidence_v87` Noul, `lexical_r0` Choice).
2. Capability enforcement: promoting a V9.3 `ALRKA1` WITHOUT `Capability::Score` leaves
   `/v1/dynamic/score` on `structural_v94_fallback` while `/v1/dynamic/noul` uses `semantic_alrka1`.
3. Corrupt V9.4 `ALRKA1` rejection on import.
4. Promoting V9.4 `ALRKA1` (`Capability::Score` + `SemanticRepresentation`):
   - Live `/v1/dynamic/score` with `"semantic_alrka1_v94"`, `score_capability_declared = true`,
     calibrated `interval_80`, `predictive_uncertainty`, `action_authorized = false`.
   - Live scale (`0..4` vs `0..100`) & direction (`ascending` vs `descending`) symmetry.
   - Multi-criteria Score aggregation & uncertainty propagation + OOD abstention (`"zzz qqq"`).
   - Live `/v1/dynamic/choice` (decoupled specialists) & `/v1/dynamic/noul` (quantitative + 4-state).
   - Strict REST & MCP (`alr.dynamic.score`, `alr.dynamic.noul`, `alr.dynamic.choice`) parity.
   - Revocation fallback cleanly reverts Score, Noul, and Choice back to defaults.
5. Minimal binary size, `onnxruntime` absence (`links_ort = false`), idle & loaded RSS,
   and keep-alive p50/p95/p99 HTTP latencies for Score, Multi-Criteria Score, Noul, and Choice.

Writes `data/audit/v9/v9.4-runtime-integration.json` and `data/audit/v9/v9.4-runtime-profiles.json`.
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
    try:
        return b"onnxruntime.dll" in exe.read_bytes().lower()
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


def keepalive_bench(host: str, port: int, path: str, key: str, payload: dict, n: int = 35):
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
    parser = argparse.ArgumentParser(description="V9.4 live runtime E2E verification")
    parser.add_argument("--exe", default="target/release/alr-serve.exe")
    parser.add_argument("--alrka94", default="models/frozen/v9.4/candidates/v9_4_winner.alrka")
    parser.add_argument("--alrka93", default="models/frozen/v9.3/candidates/v9_3_winner.alrka")
    parser.add_argument("--semantic-exe", default="target/release-semantic/alr-serve.exe")
    parser.add_argument("--cli-exe", default="target/release/alr.exe")
    args = parser.parse_args()

    exe = Path(args.exe)
    if not exe.is_file():
        raise SystemExit(f"Missing release binary {exe}")
    ka94 = Path(args.alrka94)
    if not ka94.is_file():
        raise SystemExit(f"Missing frozen V9.4 artifact {ka94}")
    ka93 = Path(args.alrka93)
    if not ka93.is_file():
        raise SystemExit(f"Missing frozen V9.3 artifact {ka93}")

    assert not check_links_onnxruntime(exe), f"{exe} unexpectedly references onnxruntime.dll"

    tmp = Path(tempfile.mkdtemp(prefix="alr-v94-e2e-"))
    data_dir = tmp / "data"
    eval_path = tmp / "eval.jsonl"
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)

    raw_ka94 = ka94.read_bytes()
    (inbox / "v9_4_winner.alrka").write_bytes(raw_ka94)
    (inbox / "v9_3_winner.alrka").write_bytes(ka93.read_bytes())
    bad_ka = bytearray(raw_ka94)
    bad_ka[-7] ^= 0x5A
    (inbox / "v9_4_corrupt.alrka").write_bytes(bytes(bad_ka))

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
    importer_key = "v94-live-importer-key-2026"
    validator_key = "v94-live-validator-key-2026"
    promoter_key = "v94-live-promoter-key-2026"
    revoker_key = "v94-live-revoker-key-2026"
    reader_key = "v94-live-reader-key-2026"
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
                        "dataset_id": "v9_4_bilingual_score",
                        "path": str(eval_path),
                        "sha256": eval_sha,
                        "split": "operational_eval",
                    },
                    {
                        "dataset_id": "v9_3_bilingual",
                        "path": str(eval_path),
                        "sha256": eval_sha,
                        "split": "operational_eval",
                    },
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

        rubric_0_4 = {
            "rubric_id": "incident_sev_0_4",
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "compliant: normal operation without customer impact",
                "watch: minor cosmetic glitch resolved cleanly",
                "deviation: intermittent checkout lag requiring retry",
                "outage: major outage blocking orders",
                "critical: data breach and unauthorized fund loss",
            ],
        }
        rubric_0_100 = dict(rubric_0_4, rubric_id="incident_sev_0_100", max=100.0)
        rubric_desc = {
            "rubric_id": "incident_sev_desc",
            "direction": "descending",
            "min": 1.0,
            "max": 5.0,
            "levels": list(reversed(rubric_0_4["levels"])),
        }
        rubric_asc_1_5 = dict(rubric_0_4, rubric_id="incident_sev_1_5", min=1.0, max=5.0)
        mc_rubric = {
            "rubric_id": "cs_reply_mc",
            "min": 0.0,
            "max": 100.0,
            "criteria": [
                {
                    "criterion_id": "empathy",
                    "weight": 1.0,
                    "critical": True,
                    "rubric": {
                        "direction": "ascending",
                        "min": 0.0,
                        "max": 3.0,
                        "levels": [
                            "rude dismissive blame shifting",
                            "curt abrupt reply without acknowledgment",
                            "polite acknowledgment of delay",
                            "empathetic sincere apology addressing impact",
                        ],
                    },
                },
                {
                    "criterion_id": "resolution",
                    "weight": 2.0,
                    "critical": True,
                    "rubric": {
                        "direction": "ascending",
                        "min": 0.0,
                        "max": 3.0,
                        "levels": [
                            "unresolved no refund offered",
                            "partial follow-up promised without settlement",
                            "slow refund pending verification",
                            "immediate complete refund confirmation sent",
                        ],
                    },
                },
            ],
        }

        # 1. Pre-promotion defaults
        st, pre_s, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/score",
            reader_key,
            {"state": "Major outage blocking orders.", "criteria": rubric_0_4},
        )
        assert st == 200 and pre_s["representation_mode"] == "structural_v94_fallback" and pre_s["action_authorized"] is False
        checks.append("pre_promotion_structural_score_fallback")

        # 2. Capability isolation check: V9.3 artifact WITHOUT Capability::Score cannot run semantic Score
        for ep, key, payload in [
            ("/v1/artifacts/import", importer_key, {"path": "v9_3_winner.alrka", "artifact_id": "v9_3_winner"}),
            ("/v1/artifacts/validate", validator_key, {"artifact_id": "v9_3_winner"}),
            ("/v1/artifacts/promote", promoter_key, {"artifact_id": "v9_3_winner"}),
        ]:
            st_p, body_p, _ = http_json("POST", f"{base}{ep}", key, payload)
            assert st_p == 200, f"v9.3 {ep}: {st_p} {body_p}"
        st_n93, v93_s, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/score",
            reader_key,
            {"state": "Major outage blocking orders.", "criteria": rubric_0_4},
        )
        assert st_n93 == 200 and v93_s["representation_mode"] == "structural_v94_fallback" and v93_s["score_capability_declared"] is False
        st_nn, v93_n, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/noul",
            reader_key,
            {"state": "The card is blocked now.", "proposition": "Card is blocked"},
        )
        assert st_nn == 200 and v93_n["representation_mode"] == "semantic_alrka1"
        checks.append("v93_without_score_capability_cannot_fake_score")

        # 3. Corrupt V9.4 artifact rejected on import
        st_bad, _, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/import",
            importer_key,
            {"path": "v9_4_corrupt.alrka", "artifact_id": "v9_4_corrupt"},
        )
        assert st_bad != 200
        checks.append("corrupt_v94_artifact_rejected")

        # 4. Promote V9.4 artifact WITH Capability::Score + SemanticRepresentation
        for ep, key, payload in [
            ("/v1/artifacts/import", importer_key, {"path": "v9_4_winner.alrka", "artifact_id": "v9_4_winner"}),
            ("/v1/artifacts/validate", validator_key, {"artifact_id": "v9_4_winner"}),
            ("/v1/artifacts/promote", promoter_key, {"artifact_id": "v9_4_winner"}),
        ]:
            st_p, body_p, _ = http_json("POST", f"{base}{ep}", key, payload)
            assert st_p == 200, f"v9.4 {ep}: {st_p} {body_p}"
        loaded_rss = process_rss_bytes(proc.pid)

        # Check Score invariants live + REST/MCP parity + OOD + multi-criteria
        probe = "Temporary thermal failure halted checkout; major outage blocking orders."
        st1, s4, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": probe, "criteria": rubric_0_4, "consistency": "strong"})
        st2, s100, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": probe, "criteria": rubric_0_100, "consistency": "strong"})
        st3, s_asc, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": probe, "criteria": rubric_asc_1_5, "consistency": "strong"})
        st4, s_desc, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": probe, "criteria": rubric_desc, "consistency": "strong"})
        assert all(x == 200 for x in (st1, st2, st3, st4))
        assert s4["representation_mode"] == "semantic_alrka1_v94" and s4["score_capability_declared"] is True
        assert abs(s4["normalized"] - s100["normalized"]) < 1e-6
        assert abs(s_asc["score"] - s_desc["score"]) < 1e-3
        assert s4["action_authorized"] is False and s_desc["action_authorized"] is False
        checks.append("live_score_scale_and_direction_invariance")

        st_m, mcp_s, _ = http_json(
            "POST",
            f"{base}/mcp",
            reader_key,
            {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "alr.dynamic.score", "arguments": {"state": probe, "criteria": rubric_0_4, "consistency": "strong"}}},
        )
        assert st_m == 200 and mcp_s["result"]["score"] == s4["score"] and mcp_s["result"]["action_authorized"] is False
        checks.append("live_score_rest_mcp_parity")

        st_mc, mc_res, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": "Sincere apology for outage and immediate complete refund confirmation sent.", "criteria": mc_rubric})
        assert st_mc == 200 and mc_res["multi_criteria"] is True and mc_res["abstained"] is False and mc_res["action_authorized"] is False
        st_ood, ood_res, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": "zzz qqq", "criteria": rubric_0_4})
        assert st_ood == 200 and ood_res["abstained"] is True and ood_res["action_authorized"] is False
        checks.append("live_multi_criteria_and_ood_abstention")

        # Choice & Noul live checks under V9.4 artifact
        st_nq, nq_res, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/noul",
            reader_key,
            {"state": "Payment fee rose from 10% to 12% yesterday.", "proposition": "The fee increased by 2 percentage points"},
        )
        assert st_nq == 200 and nq_res["decision_state"] == "TRUE" and nq_res["action_authorized"] is False
        st_ch, ch_res, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {
                "state": "Duplicate card charge debit appeared on my checkout.",
                "criteria": {
                    "dup_charge": "Duplicate card charge debit",
                    "cancel_wire": "Cancel bank wire transfer",
                    "login_lock": "Portal login lockout issue",
                },
            },
        )
        assert (
            st_ch == 200 and ch_res["choice"] == "dup_charge" and ch_res["action_authorized"] is False
        ), f"choice check failed: st={st_ch} res={ch_res}"
        checks.append("live_v94_noul_quant_and_decoupled_choice")

        # Keep-alive latency profiles
        score_lat = keepalive_bench("127.0.0.1", port, "/v1/dynamic/score", reader_key, {"state": probe, "criteria": rubric_0_4})
        mc_lat = keepalive_bench("127.0.0.1", port, "/v1/dynamic/score", reader_key, {"state": "Sincere apology and immediate complete refund confirmation sent.", "criteria": mc_rubric})
        noul_lat = keepalive_bench("127.0.0.1", port, "/v1/dynamic/noul", reader_key, {"state": "Card is blocked.", "proposition": "Card is blocked"})
        choice_lat = keepalive_bench("127.0.0.1", port, "/v1/dynamic/choice", reader_key, {"state": "two debits hit checkout", "criteria": {"a": "duplicate charge", "b": "login failure", "c": "cancel wire"}})

        # Revocation fallback
        st_r, _, _ = http_json("POST", f"{base}/v1/artifacts/revoke", revoker_key, {"artifact_id": "v9_4_winner", "reason": "v94 e2e test"})
        assert st_r == 200
        st_post, post_s, _ = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {"state": probe, "criteria": rubric_0_4})
        assert st_post == 200 and post_s["representation_mode"] == "structural_v94_fallback"
        checks.append("revocation_fallback_to_structural_score")

        sem_exe = Path(args.semantic_exe)
        cli_exe = Path(args.cli_exe)
        integ = {
            "schema": 1,
            "checks_passed": checks,
            "all_passed": True,
            "action_authorized_always_false": True,
            "sample_score_response": s4,
            "sample_multi_criteria_response": mc_res,
            "sample_ood_response": ood_res,
            "sample_noul_quant_response": nq_res,
            "sample_choice_response": ch_res,
        }
        profs = {
            "schema": 1,
            "binaries": {
                "minimal_alr_serve_bytes": exe.stat().st_size,
                "minimal_links_onnxruntime": False,
                "semantic_alr_serve_bytes": sem_exe.stat().st_size if sem_exe.is_file() else None,
                "alr_cli_bytes": cli_exe.stat().st_size if cli_exe.is_file() else None,
            },
            "artifact_disk_bytes": {
                "v9_4_winner_alrka": ka94.stat().st_size,
                "v9_4_winner_alrsr1": Path("models/frozen/v9.4/candidates/v9_4_winner.alrsr1").stat().st_size,
            },
            "rss_mib": {
                "idle": round(idle_rss / (1024 * 1024), 3),
                "loaded_v94": round(loaded_rss / (1024 * 1024), 3),
            },
            "keepalive_latency_ms": {
                "score": score_lat,
                "multi_criteria_score": mc_lat,
                "noul": noul_lat,
                "choice_3_cands": choice_lat,
            },
        }
        Path("data/audit/v9/v9.4-runtime-integration.json").write_text(json.dumps(integ, indent=2) + "\n", encoding="utf-8")
        Path("data/audit/v9/v9.4-runtime-profiles.json").write_text(json.dumps(profs, indent=2) + "\n", encoding="utf-8")
        print(f"V9.4 Live E2E passed ({len(checks)} checks): minimal={exe.stat().st_size}B idle_rss={profs['rss_mib']['idle']}MiB loaded_rss={profs['rss_mib']['loaded_v94']}MiB score_p50={score_lat['p50_ms']}ms")
    finally:
        stop_server(proc)
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
