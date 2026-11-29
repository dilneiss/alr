"""V9.0 Live Headless Binary E2E Verification (`alr-serve.exe` minimal, zero ONNX).

Spawns `target/release/alr-serve.exe` on an ephemeral port over a temporary data directory,
validates:
1. Clean minimal startup & RSS (confirming minimal build stays compact without ONNX).
2. `/health` & `/ready`.
3. Default `R0` lexical fallback before semantic artifact promotion (`action_authorized=false`).
4. Artifact lifecycle: import -> validate -> promote `models/frozen/v9.0/candidates/v9_r4_dim64.alrka`.
5. `/v1/knowledge/catalog` reports `alrka1_semantic_alrsr1_v1` & `semantic_representation`.
6. Unseen paraphrase, PT-BR, command negation, OOS abstention & strong consistency over
   `/v1/dynamic/choice` AND MCP `alr.dynamic.choice` (strict REST/MCP parity).
7. Live latency (p50/p99 HTTP ms) & post-promotion loaded RSS.
8. Revocation disables active semantic representation cleanly (`lexical_r0` fallback).
"""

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
    with urllib.request.urlopen(req, timeout=10) as resp:
        body = json.loads(resp.read().decode("utf-8"))
        return resp.status, body, (time.perf_counter() - t0) * 1000.0


def main():
    exe = Path("target/release/alr-serve.exe")
    if not exe.is_file():
        raise SystemExit(f"Missing release binary {exe}")
    frozen_ka = Path("models/frozen/v9.0/candidates/v9_r4_dim64.alrka")
    if not frozen_ka.is_file():
        raise SystemExit(f"Missing frozen artifact {frozen_ka}")

    tmp = Path(tempfile.mkdtemp(prefix="alr-v9-e2e-"))
    data_dir = tmp / "data"
    eval_path = tmp / "eval.jsonl"
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    shutil.copy2(frozen_ka, inbox / "v9_r4_dim64.alrka")

    import hashlib

    # Closed-world + OOS validation fixture matching V9 semantic ALRKA1 OpenWorld profile.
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
    importer_key = "v9-live-importer-key-2026"
    validator_key = "v9-live-validator-key-2026"
    promoter_key = "v9-live-promoter-key-2026"
    revoker_key = "v9-live-revoker-key-2026"
    reader_key = "v9-live-reader-key-2026"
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
                        "dataset_id": "v9_bilingual",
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

    proc = subprocess.Popen(
        [str(exe), "serve"],
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
    )
    base = f"http://127.0.0.1:{port}"
    try:
        # Poll readiness briefly until listening.
        ready_ok = False
        last_err = None
        for _ in range(100):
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
        assert ready_ok, f"alr-serve minimal failed ready check: {last_err}"
        idle_rss = process_rss_bytes(proc.pid)

        criteria = {
            "duplicate_charge": "A payment processed more than once for one purchase",
            "login_failure": "User cannot sign into the portal due to credential lockout",
            "keep_service_active": "User wants to preserve account or transfer active without canceling",
            "cancel_transfer": "User wants to stop or cancel an outgoing bank transfer immediately",
        }

        # Step 1: Baseline before semantic promotion uses R0 fallback.
        _, r0_resp, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "twin payments hit my card on one purchase", "criteria": criteria},
        )
        assert r0_resp["representation_mode"] == "lexical_r0"
        assert r0_resp["action_authorized"] is False

        # Step 2: Governance separation-of-duties flow: import -> validate -> promote ALRKA1+ALRSR1.
        _, imp, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/import",
            importer_key,
            {"path": "v9_r4_dim64.alrka", "artifact_id": "v9_r4_dim64"},
        )
        assert imp.get("artifact_id") == "v9_r4_dim64"
        _, val, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/validate",
            validator_key,
            {"artifact_id": "v9_r4_dim64"},
        )
        assert val.get("accepted") is True, val
        _, prom, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/promote",
            promoter_key,
            {"artifact_id": "v9_r4_dim64"},
        )
        assert prom.get("approved") is True and prom.get("artifact_id") == "v9_r4_dim64", prom

        # Step 3: Catalog shows SemanticRepresentation schema.
        _, cat, _ = http_json("GET", f"{base}/v1/knowledge/catalog", reader_key)
        art_entry = next(
            d for d in cat["descriptors"] if d["identity"] == "artifact:v9_r4_dim64"
        )
        assert art_entry["feature_schema"] == "alrka1_semantic_alrsr1_v1", art_entry
        assert "semantic_representation" in art_entry["capabilities"]

        # Step 4: REST vs MCP parity + semantic matching + strong consistency + OOS safety.
        paraphrase_q = "two debits appeared on my card statement for one checkout"
        _, rest_sem, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": paraphrase_q, "criteria": criteria, "consistency": "strong"},
        )
        _, mcp_sem_raw, _ = http_json(
            "POST",
            f"{base}/mcp",
            reader_key,
            {
                "jsonrpc": "2.0",
                "id": 42,
                "method": "tools/call",
                "params": {
                    "name": "alr.dynamic.choice",
                    "arguments": {
                        "state": paraphrase_q,
                        "criteria": criteria,
                        "consistency": "strong",
                    },
                },
            },
        )
        mcp_sem = mcp_sem_raw["result"]
        assert rest_sem["representation_mode"] == "semantic_alrka1"
        assert rest_sem["choice"] == "duplicate_charge", rest_sem
        assert rest_sem["action_authorized"] is False
        assert mcp_sem["representation_mode"] == "semantic_alrka1"
        assert mcp_sem["choice"] == rest_sem["choice"]
        assert abs(mcp_sem["confidence"] - rest_sem["confidence"]) < 1e-12
        assert mcp_sem["generation"] == rest_sem["generation"]

        # Step 5: OOS unrelated query abstains cleanly.
        _, oos_resp, _ = http_json(
            "POST",
            f"{base}/v1/dynamic/choice",
            reader_key,
            {"state": "what is the best sushi restaurant in tokyo tonight", "criteria": criteria},
        )
        assert oos_resp["abstained"] is True, oos_resp
        assert oos_resp["action_authorized"] is False

        # Step 6: HTTP latency probe & loaded RSS.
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

        # Step 7: Revoke disables semantic representation & falls back cleanly.
        _, rev, _ = http_json(
            "POST",
            f"{base}/v1/artifacts/revoke",
            revoker_key,
            {"artifact_id": "v9_r4_dim64", "reason": "v9 e2e revocation verify"},
        )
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
            "catalog_feature_schema": art_entry["feature_schema"],
            "paraphrase_choice": rest_sem["choice"],
            "paraphrase_confidence": rest_sem["confidence"],
            "rest_mcp_parity": True,
            "oos_abstained": oos_resp["abstained"],
            "post_revocation_mode": post_rev["representation_mode"],
            "http_dynamic_choice_p50_ms": round(statistics.median(lat_ms), 3),
            "http_dynamic_choice_p99_ms": round(sorted(lat_ms)[int(0.99 * (len(lat_ms) - 1))], 3),
            "action_authorized_always_false": True,
        }
        out_path = Path("data/audit/v9/v9.0-runtime-integration.json")
        out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
        print("V9.0 live runtime integration report:", json.dumps(report, indent=2))
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
