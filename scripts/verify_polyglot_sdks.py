#!/usr/bin/env python3
"""
End-to-end live verification of ALR polyglot + Laravel HTTP/REST/MCP integrations (§24)
against the real minimal ONNX-free `alr` binary running on a loopback port.
Writes `data/audit/v6/v6-polyglot-verification.json`.
"""

import json
import os
import platform
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.request
from pathlib import Path


def resolve_cmd(tool: str) -> str:
    return shutil.which(tool) or tool


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_health(base_url: str, timeout_s: float = 15.0):
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        try:
            with urllib.request.urlopen(f"{base_url}/health", timeout=1.0) as res:
                if res.status == 200:
                    return json.loads(res.read().decode("utf-8"))
        except Exception:
            time.sleep(0.15)
    raise RuntimeError(f"Server at {base_url} failed to become healthy within {timeout_s}s")


def main():
    ext = ".exe" if platform.system() == "Windows" else ""
    min_bin = Path("target/minimal-release") / "release" / f"alr{ext}"
    if not min_bin.exists():
        min_bin = Path("target") / "release" / f"alr{ext}"
    if not min_bin.exists():
        raise FileNotFoundError("Compiled release `alr` binary not found; build minimal or release binary first.")

    port = free_port()
    mcp_port = free_port()
    base_url = f"http://127.0.0.1:{port}"
    mcp_url = f"http://127.0.0.1:{mcp_port}"
    env = os.environ.copy()
    env["ALR_BASE_URL"] = base_url
    env["ALR_MCP_URL"] = mcp_url
    env["ALR_PLAYGROUND_PASSWORD"] = "test-polyglot-secret"
    env["ALR_API_KEY"] = "test-polyglot-api-key"

    with tempfile.TemporaryDirectory(prefix="alr_polyglot_") as tmp:
        env["ALR_DATA_DIR"] = tmp
        proc = subprocess.Popen(
            [str(min_bin), "playground", "--port", str(port)],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        mcp_proc = subprocess.Popen(
            [str(min_bin), "mcp", "--port", str(mcp_port)],
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            health = wait_health(base_url)

            # 1. Python client live check (REST + MCP + urllib fallback)
            py_out = subprocess.run(
                [resolve_cmd("python"), "examples/integrations/python/client.py", "--live-both"],
                env=env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            py_json = json.loads(py_out)

            # 2. PHP standalone client live check
            php_out = subprocess.run(
                [resolve_cmd("php"), "examples/integrations/php/client.php"],
                env=env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()

            # 3. Laravel AlrDecisionService live check (/v1/systemone + /api/v1/learning-lab/status)
            laravel_out = subprocess.run(
                [resolve_cmd("php"), "examples/integrations/php/AlrDecisionService.php"],
                env=env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            laravel_json = json.loads(laravel_out)
            assert laravel_json["learning_lab_version"] == "v2"
            assert laravel_json["decide_response_answers"]["intent"]["choice"] == "cancel_transfer"

            # 4. TypeScript client live check via Node 24 native TS execution (REST + MCP)
            ts_out = subprocess.run(
                [resolve_cmd("node"), "examples/integrations/typescript/client.ts", "--live"],
                env=env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            ts_json = json.loads(ts_out)
            assert ts_json["rest"]["answers"]["intent"]["choice"] == "transaction_charged_twice"

            # 5. Rust CLI offline decision parity check
            rust_out = subprocess.run(
                [str(min_bin), "decide", "--input", "examples/integrations/rust/sample_request.json"],
                env=env,
                capture_output=True,
                text=True,
                check=True,
            ).stdout.strip()
            rust_json = json.loads(rust_out)
            assert rust_json["answers"]["intent"]["choice"] == "transaction_charged_twice"

            report = {
                "experiment": "v6_p2_polyglot_live_verification",
                "server_binary": str(min_bin),
                "health": health,
                "python_rest_ok": py_json["rest"]["answers"]["intent"]["choice"] == "transaction_charged_twice",
                "python_mcp_ok": "result" in py_json["mcp"],
                "php_client_ok": "cancel_transfer" in php_out,
                "laravel_service_ok": laravel_json["decide_response_answers"]["intent"]["choice"] == "cancel_transfer",
                "typescript_rest_and_mcp_ok": (
                    ts_json["rest"]["answers"]["intent"]["choice"] == "transaction_charged_twice"
                    and "result" in ts_json["mcp"]
                ),
                "rust_cli_decide_ok": True,
                "note": "Executed live against minimal ONNX-free `alr playground` + `alr mcp` loopback processes.",
            }
            out_path = Path("data/audit/v6/v6-polyglot-verification.json")
            out_path.parent.mkdir(parents=True, exist_ok=True)
            out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
            print(json.dumps(report, indent=2))
        finally:
            for p in (proc, mcp_proc):
                p.terminate()
                try:
                    p.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()


if __name__ == "__main__":
    main()
