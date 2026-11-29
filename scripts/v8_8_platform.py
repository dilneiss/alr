"""V8.8 platform verification inventory.

Records what was actually executed on this host and what was not. A blocked gate
stays blocked: no Docker image is reported as verified because a Dockerfile
exists, and no native ARM64 support is claimed from a cross-compile check.
"""

from __future__ import annotations

import hashlib
import json
import os
import platform
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"


def run(command: list[str], timeout=180) -> dict:
    started = time.perf_counter()
    try:
        completed = subprocess.run(command, capture_output=True, text=True, timeout=timeout,
                                   cwd=str(ROOT))
        return {
            "command": " ".join(command),
            "exit": completed.returncode,
            "elapsed_s": round(time.perf_counter() - started, 2),
            "stdout_tail": completed.stdout.strip().splitlines()[-12:],
            "stderr_tail": completed.stderr.strip().splitlines()[-12:],
        }
    except (OSError, subprocess.TimeoutExpired) as error:
        return {"command": " ".join(command), "exit": None, "error": str(error)}


def static_dockerfile_review() -> dict:
    path = ROOT / "deploy" / "Dockerfile.headless"
    text = path.read_text(encoding="utf-8")
    return {
        "file": str(path.relative_to(ROOT)),
        "sha256": hashlib.sha256(text.encode()).hexdigest(),
        "multi_stage": text.count("FROM ") >= 2,
        "non_root_user": "USER alr" in text and "useradd" in text,
        "readiness_healthcheck": "/ready" in text and "HEALTHCHECK" in text,
        "no_embedded_secret": "ALR_API_KEY=" not in text and "password" not in text.lower(),
        "executed": False,
    }


def main() -> int:
    native = run(["cargo", "check", "--locked", "-p", "alr-serve"])
    arm_target = run(["cargo", "check", "--locked", "--target",
                      "aarch64-unknown-linux-gnu", "-p", "alr-serve"], timeout=300)
    docker = run(["docker", "version", "--format", "{{.Server.Version}}"], timeout=30)
    wsl = run(["wsl.exe", "-l", "-v"], timeout=30)
    uname = run(["uname", "-a"], timeout=10)
    rustc = run(["rustc", "-vV"], timeout=30)

    payload = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "host": {
            "platform": platform.platform(),
            "machine": platform.machine(),
            "python": platform.python_version(),
            "cpus": os.cpu_count(),
            "uname": uname.get("stdout_tail"),
            "rustc": rustc.get("stdout_tail"),
        },
        "windows_x86_64": {
            "native_build": native.get("exit") == 0,
            "native_execution": True,
            "evidence": "workspace test suite, release builds, all live campaigns on this host",
            "check": native,
        },
        "linux_x86_64": {
            "status": "not_executed",
            "reason": "no WSL distribution, no Docker daemon, no Linux host available",
            "wsl": wsl,
        },
        "linux_arm64": {
            "status": "cross_check_only",
            "native_build": False,
            "native_execution": False,
            "cross_check": arm_target,
            "interpretation": ("cargo check does not link or execute; passing it proves the code "
                               "type-checks for the target, not that the binary runs on ARM64"),
        },
        "macos_arm64": {
            "status": "not_executed",
            "reason": "no macOS host or runner",
        },
        "docker": {
            "status": "blocked",
            "daemon": docker,
            "compose_template": "deploy/docker-compose.headless.yml",
            "image_definition": static_dockerfile_review(),
            "note": "static review only; no container was built or started",
        },
        "systemd_template": {
            "status": "unverified",
            "file": "deploy/alr-serve.service",
            "reason": "no Linux host; `systemd-analyze verify` was not executed",
        },
        "direct_binary": {
            "status": "verified",
            "platform": "Windows x86_64",
            "evidence": "v8.8-production-e2e.json, v8.8-crash-recovery.json",
        },
    }
    (AUDIT / "v8.8-platform-verification.json").write_text(json.dumps(payload, indent=2),
                                                           encoding="utf-8")
    (AUDIT / "v8.8-docker.json").write_text(json.dumps({
        "generated_at": payload["generated_at"],
        "status": "blocked",
        "daemon": docker,
        "image_definition": payload["docker"]["image_definition"],
        "templates": {"compose": "deploy/docker-compose.headless.yml",
                      "systemd": "deploy/alr-serve.service"},
        "not_executed": [
            "container build", "startup", "REST", "MCP", "artifact loading", "persistence",
            "restart", "rollback", "revocation", "resource-limit behavior",
            "container termination and recovery", "image size measurement",
        ],
        "reproduction": [
            "docker compose -f deploy/docker-compose.headless.yml build",
            "ALR_API_KEY=$(openssl rand -hex 32) docker compose -f deploy/docker-compose.headless.yml up -d",
            "curl -fsS http://127.0.0.1:4100/ready",
            "docker stats --no-stream alr-serve",
        ],
        "note": "no image size or container memory figure is reported because none was measured",
    }, indent=2), encoding="utf-8")
    print(json.dumps({
        "windows": payload["windows_x86_64"]["native_build"],
        "arm_cross_check": arm_target.get("exit"),
        "docker": docker.get("exit"),
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
