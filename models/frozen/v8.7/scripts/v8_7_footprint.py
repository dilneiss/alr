"""V8.7 binary footprint, dependency count and startup measurement.

Three genuinely different binaries are measured and never compared as if they
had the same functionality:

* `alr-serve` minimal — serving + learning + governance, no ONNX;
* `alr-serve` semantic — the same plus the optional local encoder;
* `alr` CLI — the full command surface.

The script records executable bytes, resolved normal dependency packages,
cold-start time to `/health` and idle RSS for the minimal server.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
WORK = ROOT / "target" / "v87-footprint"
PORT = 3951
BINARIES = {
    "alr_serve_minimal": ROOT / "target" / "release" / ("alr-serve-minimal.exe" if os.name == "nt" else "alr-serve-minimal"),
    "alr_serve_semantic": ROOT / "target" / "release" / ("alr-serve-semantic.exe" if os.name == "nt" else "alr-serve-semantic"),
    "alr_cli": ROOT / "target" / "release" / ("alr.exe" if os.name == "nt" else "alr"),
}
MINIMAL = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")


def dependency_count(package: str, features: list[str]) -> int | None:
    command = ["cargo", "tree", "-p", package, "--edges", "normal", "--prefix", "none", "--locked"]
    if features:
        command += ["--features", ",".join(features)]
    try:
        out = subprocess.check_output(command, cwd=str(ROOT), text=True, stderr=subprocess.DEVNULL)
    except subprocess.CalledProcessError:
        return None
    packages = {line.strip() for line in out.splitlines() if line.strip() and not line.startswith("warning")}
    return len(packages)


def environment(work: Path) -> dict:
    work.mkdir(parents=True, exist_ok=True)
    principals = work / "principals.json"
    principals.write_text(json.dumps([{
        "actor": "reader", "tenant": "default", "api_key": "v87-footprint-reader-key-01",
        "permissions": ["infer"],
    }]), encoding="utf-8")
    (work / "data").mkdir(exist_ok=True)
    (work / "artifacts" / "inbox").mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(PORT),
        "ALR_LOG_LEVEL": "error",
        "ALR_DATA_DIR": str(work / "data"),
        "ALR_ARTIFACT_DIR": str(work / "artifacts"),
        "ALR_PRINCIPALS": str(principals),
        "ALR_TENANT": "default",
        "ALR_CALIBRATION": "off",
        "ALR_LEARNING": "off",
        "ALR_TEACHER": "off",
        "ALR_CASCADE": "on",
    })
    return env


def health() -> bool:
    try:
        connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=2)
        connection.request("GET", "/health")
        response = connection.getresponse()
        response.read()
        connection.close()
        return response.status == 200
    except OSError:
        return False


def rss(pid: int) -> int | None:
    if os.name == "nt":
        try:
            out = subprocess.check_output(
                ["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
                text=True, stderr=subprocess.DEVNULL,
            )
            import csv, io
            for row in csv.reader(io.StringIO(out)):
                if len(row) >= 5 and row[1].strip() == str(pid):
                    return int("".join(ch for ch in row[4] if ch.isdigit())) * 1024
        except Exception:
            return None
        return None
    try:
        with open(f"/proc/{pid}/status", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1]) * 1024
    except OSError:
        return None
    return None


def startup(work: Path) -> dict:
    if WORK.exists():
        shutil.rmtree(WORK)
    env = environment(work)
    timings = []
    idle = None
    for run in range(3):
        started = time.perf_counter()
        process = subprocess.Popen(
            [str(MINIMAL)], env=env, cwd=str(ROOT),
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        try:
            deadline = time.time() + 60
            while time.time() < deadline and not health():
                time.sleep(0.01)
            elapsed = (time.perf_counter() - started) * 1000.0
            timings.append(elapsed)
            if run == 0:
                time.sleep(1.0)
                idle = rss(process.pid)
        finally:
            process.terminate()
            try:
                process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                process.kill()
        time.sleep(0.4)
    return {"runs_ms": timings, "idle_rss_bytes": idle}


def main() -> int:
    sizes = {}
    for name, path in BINARIES.items():
        sizes[name] = {
            "path": str(path.relative_to(ROOT)),
            "exists": path.exists(),
            "bytes": path.stat().st_size if path.exists() else None,
            "mib": round(path.stat().st_size / (1024 * 1024), 3) if path.exists() else None,
            "sha256": hashlib.sha256(path.read_bytes()).hexdigest() if path.exists() else None,
        }
    boot = startup(WORK)
    report = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "provenance": {
            "source_revision": subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=str(ROOT), text=True).strip(),
            "worktree_clean": not subprocess.check_output(
                ["git", "status", "--porcelain"], cwd=str(ROOT), text=True).strip(),
            "profile": "release",
            "os": os.name,
            "arch": os.uname().machine if hasattr(os, "uname") else os.environ.get("PROCESSOR_ARCHITECTURE"),
            "toolchain": subprocess.check_output(["rustc", "--version"], cwd=str(ROOT), text=True).strip(),
            "reproduction": "python scripts/v8_7_footprint.py",
        },
        "binaries": sizes,
        "dependencies": {
            "alr_serve_minimal": dependency_count("alr-serve", []),
            "alr_serve_semantic": dependency_count("alr-serve", ["semantic"]),
            "alr_cli": dependency_count("alr-cli", []),
            "method": "cargo tree --edges normal --prefix none, unique package lines",
        },
        "startup": {
            "binary": "alr-serve minimal release",
            "cold_start_ms": boot["runs_ms"],
            "cold_start_p50_ms": sorted(boot["runs_ms"])[len(boot["runs_ms"]) // 2] if boot["runs_ms"] else None,
            "idle_rss_bytes": boot["idle_rss_bytes"],
        },
        "functional_differences": {
            "alr_serve_minimal": "serving, governance, learning, dynamic intelligence; no ONNX encoder",
            "alr_serve_semantic": "minimal plus the optional local E5/NLI encoder behind the `semantic` feature",
            "alr_cli": "full command surface including teacher adapter, verification and operations tools",
        },
        "limitations": [
            "Windows executables include PE metadata; Linux sizes are not measured on this host",
            "dependency counts are package counts, not transitive code size",
            "RSS is sampled from the OS process table",
            "the semantic binary is not started here because no verified model is downloaded",
        ],
    }
    AUDIT.mkdir(parents=True, exist_ok=True)
    (AUDIT / "v8.7-binary-footprint.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    for name, entry in sizes.items():
        print(f"{name}: {entry['mib']} MiB")
    print(f"deps: {report['dependencies']}")
    print(f"cold start: {boot['runs_ms']} idle RSS: {boot['idle_rss_bytes']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
