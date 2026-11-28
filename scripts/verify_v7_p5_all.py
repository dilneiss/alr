#!/usr/bin/env python3
"""
ALR V7 Phase 5 verification harness:
1. 23-crate functional verification matrix + dual-binary Polyglot SDK parity (`data/audit/v7/v7-functional-matrix.json`)
2. Live Linux Docker verification for `alr:minimal` and `alr:semantic` (`data/audit/v7/v7-docker-verify.json`)
"""

import argparse
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

WORKSPACE_CRATES = [
    ("alr-core", "Core domain traits & I/O-free state/action types", False),
    ("alr-spatial", "2D/3D spatial grid & coordinate primitives", False),
    ("alr-execution", "Safe OS input rate-limiting & dry-run actuator", False),
    ("alr-sandbox", "Isolated sandbox policy execution constraints", False),
    ("alr-validation", "Validation gates & invariant assertions", False),
    ("alr-world", "Simulated 3D lab environments for embodied transfer", False),
    ("alr-perception", "Raw RGBA visual parsing, attributes, CCTV & screen error detection", False),
    ("alr-models", "Distillation, sparse linear/CSR, calibration, OOD OW-V3, ALRCS2, JEV, EWC", False),
    ("alr-snake", "Snake physics, renderer & benchmark environment", False),
    ("alr-learning", "Tabular Q-learning, Bellman update & experience replay", False),
    ("alr-improvement", "Self-improvement hypotheses & rollback tracking", False),
    ("alr-multiagent", "Multi-agent coordination & shared arbitration", False),
    ("alr-llm", "LlmTeacher abstraction, MockLlmTeacher & OpenAI-compatible bridge", False),
    ("alr-memory", "SQLite WAL memory, Qdrant store & retrieval evaluator", False),
    ("alr-browser", "Chromium CDP driver, resilient targets & idempotent web actions", False),
    ("alr-connectors", "HMAC webhooks, TaskQueue, SecretRedactor, approvals & trading desk", False),
    ("alr-semantic", "Optional ONNX Runtime (e5-small encoder & NLI cross-encoder)", True),
    ("alr-environment", "Unified environment adapters (Snake, Support, 3D Lab)", False),
    ("alr-transfer", "Cross-domain capability registry & skill transfer", False),
    ("alr-games", "8-game local evaluation arena", False),
    ("alr-agent", "SupportAgent, BrowserAgent, SystemOneEngine & SecurityRedTeamAuditor", False),
    ("alr-mcp", "Axum JSON-RPC 2.0 MCP server exposing alr.decide & runtime tools", False),
    ("alr-cli", "Unified `alr` binary, Axum Playground/HTTP server & Learning Lab", True),
]

TEST_SUMMARY_RE = re.compile(
    r"test result:\s+(\w+)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;"
)


def resolve_bin(cmd: str) -> str:
    return shutil.which(cmd) or cmd


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def http_req(url: str, method: str = "GET", payload=None, headers=None, timeout: float = 5.0):
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    req_headers = {"Content-Type": "application/json"} if payload is not None else {}
    if headers:
        req_headers.update(headers)
    req = urllib.request.Request(url, data=data, headers=req_headers, method=method)
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        raw = resp.read().decode("utf-8")
        return resp.status, json.loads(raw) if raw.strip() else {}


def parse_cargo_test_totals(output: str) -> dict:
    passed = 0
    failed = 0
    ignored = 0
    suites = 0
    for m in TEST_SUMMARY_RE.finditer(output):
        suites += 1
        passed += int(m.group(2))
        failed += int(m.group(3))
        ignored += int(m.group(4))
    return {"suites": suites, "passed": passed, "failed": failed, "ignored": ignored}


def run_23_crate_matrix() -> dict:
    rows = []
    tot_passed = 0
    tot_failed = 0
    tot_ignored = 0
    for name, role, optional_onnx in WORKSPACE_CRATES:
        cmd = ["cargo", "test", "-p", name, "--no-fail-fast"]
        if name == "alr-cli":
            cmd = [
                "cargo",
                "test",
                "-p",
                "alr-cli",
                "--lib",
                "--bins",
                "--test",
                "v3_semantic_integrity_tests",
                "--test",
                "v4_security_and_semantics_tests",
                "--test",
                "v5_rest_mcp_parity_tests",
                "--test",
                "v5_http_security_tests",
                "--test",
                "v6_security_certification_tests",
                "--test",
                "v7_transport_parity_tests",
                "--test",
                "v7_reliability_and_security_tests",
                "--no-fail-fast",
            ]
        proc = subprocess.run(cmd, capture_output=True, text=True)
        combined = proc.stdout + "\n" + proc.stderr
        counts = parse_cargo_test_totals(combined)
        tot_passed += counts["passed"]
        tot_failed += counts["failed"]
        tot_ignored += counts["ignored"]
        status = "passed" if proc.returncode == 0 else "failed"
        rows.append(
            {
                "crate": name,
                "role": role,
                "optional_onnx": optional_onnx,
                "status": status,
                "returncode": proc.returncode,
                **counts,
            }
        )
        print(f"  [matrix] {name:<18} status={status} passed={counts['passed']} failed={counts['failed']}")
        if proc.returncode != 0:
            raise RuntimeError(f"Crate {name} failed:\n{combined[-1500:]}")

    return {
        "crates_verified": len(rows),
        "total_passed_in_matrix": tot_passed,
        "total_failed": tot_failed,
        "total_ignored": tot_ignored,
        "crates": rows,
    }


def verify_polyglot_against_binary(bin_path: Path, tag: str) -> dict:
    if not bin_path.exists():
        return {"tag": tag, "status": "missing", "path": str(bin_path)}

    pg_port = free_port()
    mcp_port = free_port()
    api_key = f"v7-p5-{tag}-key"
    pg_pw = f"v7-p5-{tag}-pw"

    with tempfile.TemporaryDirectory() as tmp:
        pg_dir = Path(tmp) / "pg"
        mcp_dir = Path(tmp) / "mcp"
        pg_dir.mkdir(parents=True, exist_ok=True)
        mcp_dir.mkdir(parents=True, exist_ok=True)

        env = os.environ.copy()
        env["ALR_BIND_HOST"] = "127.0.0.1"
        env["ALR_API_KEY"] = api_key
        env["ALR_PLAYGROUND_PASSWORD"] = pg_pw
        env.pop("ALR_TEACHER_URL", None)

        pg = subprocess.Popen(
            [str(bin_path.resolve()), "--database-url", "sqlite://pg.db", "playground", "--port", str(pg_port)],
            cwd=str(pg_dir),
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        mcp = subprocess.Popen(
            [str(bin_path.resolve()), "--database-url", "sqlite://mcp.db", "mcp", "--port", str(mcp_port)],
            cwd=str(mcp_dir),
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        try:
            health_url = f"http://127.0.0.1:{pg_port}/health"
            mcp_url = f"http://127.0.0.1:{mcp_port}/mcp"
            deadline = time.time() + 15.0
            pg_up, mcp_up = False, False
            while time.time() < deadline:
                if not pg_up:
                    try:
                        st, _ = http_req(health_url, timeout=1.0)
                        pg_up = st == 200
                    except Exception:
                        pass
                if not mcp_up:
                    try:
                        st, _ = http_req(
                            mcp_url,
                            method="POST",
                            payload={"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
                            timeout=1.0,
                        )
                        mcp_up = st == 200
                    except Exception:
                        pass
                if pg_up and mcp_up:
                    break
                time.sleep(0.1)
            assert pg_up and mcp_up, f"Servers failed to come up for {tag}"

            sdk_env = env.copy()
            sdk_env["ALR_BASE_URL"] = f"http://127.0.0.1:{pg_port}"
            sdk_env["ALR_MCP_URL"] = f"http://127.0.0.1:{mcp_port}"

            # 1. Python client
            py_out = subprocess.run(
                [sys.executable, "examples/integrations/python/client.py", "--live-both"],
                env=sdk_env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            py_json = json.loads(py_out)

            # 2. PHP standalone + Laravel service
            php_out = subprocess.run(
                [resolve_bin("php"), "examples/integrations/php/client.php"],
                env=sdk_env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout
            laravel_out = subprocess.run(
                [resolve_bin("php"), "examples/integrations/php/AlrDecisionService.php", "--live"],
                env=sdk_env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            laravel_json = json.loads(laravel_out)

            # 3. Node 24 TypeScript client
            ts_out = subprocess.run(
                [resolve_bin("node"), "examples/integrations/typescript/client.ts", "--live"],
                env=sdk_env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            ts_json = json.loads(ts_out)

            # 4. Rust CLI offline decide
            rust_out = subprocess.run(
                [str(bin_path.resolve()), "decide", "--input", "examples/integrations/rust/sample_request.json"],
                env=sdk_env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            rust_json = json.loads(rust_out)

            # 5. Live /api/v1/decisions contract check
            _, dec_json = http_req(
                f"http://127.0.0.1:{pg_port}/api/v1/decisions",
                method="POST",
                headers={"Authorization": f"Bearer {api_key}"},
                payload={
                    "model": "alr-systemone-native-v1",
                    "state": "Please cancel my pending wire transfer immediately.",
                    "questions": {
                        "intent": {
                            "type": "choice",
                            "instructions": "Classify request",
                            "criteria": {
                                "cancel_transfer": "cancel pending bank transfer",
                                "refund_charge": "refund duplicate charge",
                            },
                        }
                    },
                },
            )

            return {
                "tag": tag,
                "binary_path": str(bin_path),
                "binary_bytes": bin_path.stat().st_size,
                "python_rest_choice": py_json["rest"]["answers"]["intent"]["choice"],
                "python_mcp_choice": py_json["mcp"]["result"]["answers"]["intent"]["choice"],
                "php_client_ok": "cancel_transfer" in php_out,
                "laravel_service_choice": laravel_json["decide_response_answers"]["intent"]["choice"],
                "laravel_lab_version": laravel_json["learning_lab_version"],
                "typescript_rest_choice": ts_json["rest"]["answers"]["intent"]["choice"],
                "typescript_mcp_choice": ts_json["mcp"]["result"]["answers"]["intent"]["choice"],
                "rust_cli_choice": rust_json["answers"]["intent"]["choice"],
                "rest_decisions_choice": dec_json["answers"]["intent"]["choice"],
                "all_ok": (
                    py_json["rest"]["answers"]["intent"]["choice"] == "transaction_charged_twice"
                    and py_json["mcp"]["result"]["answers"]["intent"]["choice"] == "transaction_charged_twice"
                    and "cancel_transfer" in php_out
                    and laravel_json["decide_response_answers"]["intent"]["choice"] == "cancel_transfer"
                    and ts_json["rest"]["answers"]["intent"]["choice"] == "transaction_charged_twice"
                    and ts_json["mcp"]["result"]["answers"]["intent"]["choice"] == "transaction_charged_twice"
                    and rust_json["answers"]["intent"]["choice"] == "transaction_charged_twice"
                    and dec_json["answers"]["intent"]["choice"] == "cancel_transfer"
                ),
            }
        finally:
            for p in (pg, mcp):
                p.terminate()
                try:
                    p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()


def parse_proc_mem(status_txt: str) -> dict:
    res = {}
    for line in status_txt.splitlines():
        if line.startswith("VmRSS:"):
            res["rss_bytes"] = int(line.split()[1]) * 1024
        elif line.startswith("VmHWM:"):
            res["peak_rss_bytes"] = int(line.split()[1]) * 1024
    return res


def verify_docker_image(image_tag: str, check_restart_persistence: bool) -> dict:
    img_bytes = int(
        subprocess.run(
            ["docker", "image", "inspect", "--format", "{{.Size}}", image_tag],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    )
    elf_bytes = int(
        subprocess.run(
            ["docker", "run", "--rm", "--entrypoint", "stat", image_tag, "-c", "%s", "/usr/local/bin/alr"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    )
    help_ok = (
        subprocess.run(
            ["docker", "run", "--rm", image_tag, "alr", "--help"],
            capture_output=True,
            text=True,
            check=True,
        ).returncode
        == 0
    )

    pg_port = free_port()
    mcp_port = free_port()
    api_key = f"docker-v7-{image_tag.replace(':', '-')}-key"
    pg_pw = "docker-v7-pg-pw"
    tag_clean = image_tag.replace(":", "_")
    pg_name = f"alr_verify_pg_{tag_clean}_{os.getpid()}"
    mcp_name = f"alr_verify_mcp_{tag_clean}_{os.getpid()}"

    with tempfile.TemporaryDirectory() as host_data:
        host_path = Path(host_data)
        try:
            subprocess.run(
                [
                    "docker", "run", "-d", "--name", pg_name,
                    "-p", f"127.0.0.1:{pg_port}:3000",
                    "-v", f"{host_path.resolve()}:/app/data",
                    "-e", "ALR_BIND_HOST=0.0.0.0",
                    "-e", f"ALR_API_KEY={api_key}",
                    "-e", f"ALR_PLAYGROUND_PASSWORD={pg_pw}",
                    image_tag,
                    "alr", "--database-url", "sqlite:///app/data/pg.db", "playground", "--port", "3000",
                ],
                check=True,
                capture_output=True,
                text=True,
            )
            subprocess.run(
                [
                    "docker", "run", "-d", "--name", mcp_name,
                    "-p", f"127.0.0.1:{mcp_port}:3001",
                    "-v", f"{host_path.resolve()}:/app/data",
                    "-e", "ALR_BIND_HOST=0.0.0.0",
                    "-e", f"ALR_API_KEY={api_key}",
                    image_tag,
                    "alr", "--database-url", "sqlite:///app/data/mcp.db", "mcp", "--port", "3001",
                ],
                check=True,
                capture_output=True,
                text=True,
            )

            health_url = f"http://127.0.0.1:{pg_port}/health"
            mcp_url = f"http://127.0.0.1:{mcp_port}/mcp"
            auth_h = {"Authorization": f"Bearer {api_key}"}

            deadline = time.time() + 20.0
            pg_up, mcp_up = False, False
            while time.time() < deadline:
                if not pg_up:
                    try:
                        st, hjson = http_req(health_url, timeout=1.0)
                        pg_up = st == 200 and hjson.get("status") == "ok"
                    except Exception:
                        pass
                if not mcp_up:
                    try:
                        st, mjson = http_req(
                            mcp_url,
                            method="POST",
                            payload={"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
                            timeout=1.0,
                        )
                        mcp_up = st == 200 and "result" in mjson
                    except Exception:
                        pass
                if pg_up and mcp_up:
                    break
                time.sleep(0.2)
            assert pg_up and mcp_up, f"Containers for {image_tag} did not become healthy"

            sample = {
                "state": "Customer reports card payment was charged twice on bank statement.",
                "questions": {
                    "intent": {
                        "type": "choice",
                        "instructions": "Classify intent",
                        "criteria": {
                            "transaction_charged_twice": "duplicate card transaction charged twice",
                            "cancel_transfer": "cancel wire transfer",
                        },
                    }
                },
            }
            _, sys1 = http_req(f"http://127.0.0.1:{pg_port}/v1/systemone", method="POST", headers=auth_h, payload=sample)
            _, dec1 = http_req(
                f"http://127.0.0.1:{pg_port}/api/v1/decisions",
                method="POST",
                headers=auth_h,
                payload={"model": "alr-systemone-native-v1", **sample},
            )
            _, mcp1 = http_req(
                mcp_url,
                method="POST",
                payload={
                    "jsonrpc": "2.0",
                    "id": 9,
                    "method": "tools/call",
                    "params": {"name": "alr.decide", "arguments": {"risk_class": "financial", "request": sample}},
                },
            )

            persistence_ok = None
            rollback_reset_ok = None
            if check_restart_persistence:
                http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/baseline", method="POST", headers=auth_h, payload={})
                http_req(
                    f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/add-example",
                    method="POST",
                    headers=auth_h,
                    payload={"text": "reverse unauthorized wire debit now", "label": "cancel_transfer"},
                )
                http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/train", method="POST", headers=auth_h, payload={})
                http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/compile", method="POST", headers=auth_h, payload={})
                http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/activate", method="POST", headers=auth_h, payload={})

                subprocess.run(["docker", "restart", pg_name], check=True, capture_output=True)
                deadline2 = time.time() + 20.0
                while time.time() < deadline2:
                    try:
                        st, _ = http_req(health_url, timeout=1.0)
                        if st == 200:
                            break
                    except Exception:
                        pass
                    time.sleep(0.2)

                _, st_after = http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/status", headers=auth_h)
                _, eval_after = http_req(
                    f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/evaluate",
                    method="POST",
                    headers=auth_h,
                    payload={"text": "Please cancel my pending wire transfer right now"},
                )
                _, inspect_after = http_req(
                    f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/inspect",
                    headers=auth_h,
                )
                persistence_ok = bool(
                    st_after.get("active_skills_count", 0) >= 4
                    and eval_after.get("intent") == "cancel_transfer"
                    and eval_after.get("envelope", {}).get("action_authorized") is False
                    and inspect_after.get("lab_version") == "v2"
                )

                _, reset_res = http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/reset", method="POST", headers=auth_h, payload={})
                _, st_reset = http_req(f"http://127.0.0.1:{pg_port}/api/v1/learning-lab/status", headers=auth_h)
                rollback_reset_ok = bool(
                    reset_res.get("reset") is True
                    and st_reset.get("active_skills_count", -1) == 0
                )

            pg_proc = subprocess.run(
                ["docker", "exec", pg_name, "cat", "/proc/1/status"],
                capture_output=True,
                text=True,
                check=True,
            ).stdout
            mcp_proc = subprocess.run(
                ["docker", "exec", mcp_name, "cat", "/proc/1/status"],
                capture_output=True,
                text=True,
                check=True,
            ).stdout

            return {
                "image": image_tag,
                "image_bytes": img_bytes,
                "image_mib": round(img_bytes / (1024 * 1024), 2),
                "elf_binary_bytes": elf_bytes,
                "elf_binary_mib": round(elf_bytes / (1024 * 1024), 2),
                "elf_lte_20_mib": elf_bytes <= 20 * 1024 * 1024,
                "cli_help_ok": help_ok,
                "rest_systemone_choice": sys1["answers"]["intent"]["choice"],
                "rest_decisions_choice": dec1["answers"]["intent"]["choice"],
                "mcp_decide_choice": mcp1["result"]["answers"]["intent"]["choice"],
                "rest_mcp_parity_ok": (
                    sys1["answers"]["intent"]["choice"]
                    == dec1["answers"]["intent"]["choice"]
                    == mcp1["result"]["answers"]["intent"]["choice"]
                    == "transaction_charged_twice"
                ),
                "persistence_across_restart_ok": persistence_ok,
                "rollback_reset_ok": rollback_reset_ok,
                "playground_proc_memory": parse_proc_mem(pg_proc),
                "mcp_proc_memory": parse_proc_mem(mcp_proc),
            }
        finally:
            subprocess.run(["docker", "rm", "-f", pg_name, mcp_name], capture_output=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["matrix", "docker", "all"], default="all")
    args = parser.parse_args()

    out_dir = Path("data/audit/v7")
    out_dir.mkdir(parents=True, exist_ok=True)

    if args.mode in ("matrix", "all"):
        matrix = run_23_crate_matrix()
        minimal_sdk = verify_polyglot_against_binary(Path("target/release/alr-minimal.exe"), "minimal")
        semantic_sdk = verify_polyglot_against_binary(Path("target/release/alr.exe"), "semantic")
        res = {
            "phase": "P5.1",
            "crate_matrix": matrix,
            "polyglot_sdks": {
                "minimal_no_default_features": minimal_sdk,
                "semantic_with_onnx": semantic_sdk,
            },
        }
        (out_dir / "v7-functional-matrix.json").write_text(json.dumps(res, indent=2), encoding="utf-8")
        print("Wrote data/audit/v7/v7-functional-matrix.json")

    if args.mode in ("docker", "all"):
        minimal_dkr = verify_docker_image("alr:minimal", check_restart_persistence=True)
        semantic_dkr = verify_docker_image("alr:semantic", check_restart_persistence=False)
        dres = {
            "phase": "P5.2",
            "alr_minimal": minimal_dkr,
            "alr_semantic": semantic_dkr,
        }
        (out_dir / "v7-docker-verify.json").write_text(json.dumps(dres, indent=2), encoding="utf-8")
        print("Wrote data/audit/v7/v7-docker-verify.json")


if __name__ == "__main__":
    main()
