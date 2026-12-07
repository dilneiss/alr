#!/usr/bin/env python3
"""C93: source-bound release loopback, strict REST/MCP parity and fallback safety."""
import argparse
import hashlib
import http.client
import json
import math
import os
import platform
import socket
import subprocess
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from pathlib import Path

import psutil
from v8_7_release_bench import CHOICE_CRITERIA, CONTRADICTION, RUBRIC
from v9_9_3_build_evidence import source_snapshot

WORKLOADS = {
    "choice": {"state": "i was charged twice for the same order", "criteria": CHOICE_CRITERIA},
    "noul": {"state": CONTRADICTION, "proposition": "was the address wrong?"},
    "score": {"state": "total outage, all customers blocked, financial loss", "criteria": RUBRIC},
}


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def reject_constant(value):
    raise ValueError("Nonfinite JSON: " + value)


def validate_result(result, capability):
    require(isinstance(result, dict) and "error" not in result, "Invalid decision")
    require(result.get("action_authorized") is False, "Missing or unsafe action authorization")
    require(result.get("capability_authorized") is False and result.get("fallback_applied") is True,
            "Unexpected governed capability state")
    require(result.get("primitive") == capability and result.get("dynamic") is True,
            "Primitive mismatch")
    require(result.get("tenant") == "default" and result.get("consistency") == "strong",
            "Tenant or consistency mismatch")
    require("artifact_sha256" not in result and "artifact_id" not in result,
            "Unexpected active artifact")
    require(result.get("representation_mode") in {
        "choice": ("lexical_r0", "abstained_unauthorized"),
        "noul": ("evidence_v87", "abstained_unauthorized"),
        "score": ("structural_v94_fallback", "abstained_unauthorized"),
    }[capability], "Unexpected representation")
    for k in ("generation", "commit_epoch", "revocation_seq", "restore_generation"):
        require(type(result.get(k)) is int and result[k] >= 0, "Invalid generation metadata")
    return json.dumps(result, sort_keys=True, separators=(",", ":"), allow_nan=False)


def fetch(conn, key, path, body=None):
    payload = json.dumps(body, allow_nan=False).encode() if body is not None else None
    start = time.perf_counter_ns()
    conn.request("POST" if body is not None else "GET", path, payload,
                 {"Authorization": "Bearer " + key, "Content-Type": "application/json"})
    response = conn.getresponse()
    raw = response.read()
    elapsed = (time.perf_counter_ns() - start) / 1e6
    return response.status, json.loads(raw, parse_constant=reject_constant), elapsed


def request(conn, key, capability, transport, body, reference=None):
    if transport == "rest":
        status, result, ms = fetch(conn, key, "/v1/dynamic/" + capability, body)
    else:
        status, envelope, ms = fetch(conn, key, "/mcp", {
            "jsonrpc": "2.0", "id": 93, "method": "tools/call",
            "params": {"name": "alr.dynamic." + capability, "arguments": body},
        })
        require(envelope.get("id") == 93 and envelope.get("jsonrpc") == "2.0"
                and "error" not in envelope, "MCP envelope mismatch")
        result = envelope.get("result")
    require(status == 200, f"HTTP {status}")
    canonical = validate_result(result, capability)
    if reference is not None:
        require(canonical == reference, "REST/MCP decision or provenance changed")
    return ms, canonical


def measure(port, key, capability, transport, body, reference, clients, count):
    def worker(n):
        with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as conn:
            return [request(conn, key, capability, transport, body, reference)[0] for _ in range(n)]
    start = time.perf_counter()
    with ThreadPoolExecutor(max_workers=clients) as pool:
        parts = list(pool.map(worker, [count // clients + (i < count % clients) for i in range(clients)]))
    wall = time.perf_counter() - start
    timings = sorted(x for part in parts for x in part)
    require(len(timings) == count and all(math.isfinite(x) and x > 0 for x in timings), "Invalid measurements")
    return dict(capability=capability, transport=transport, concurrency=clients, verified=count,
                rps_including_validation=count / wall,
                **{f"p{p}_ms": timings[math.ceil(p * count / 100) - 1] for p in (50, 95, 99)})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("binary", "build-source", "output"):
        parser.add_argument("--" + field, type=Path, required=True)
    a = parser.parse_args()
    source = source_snapshot()
    binary = a.binary.resolve()
    pin = sha(binary)
    require(a.build_source.read_text(encoding="utf8").strip() == source and not a.output.exists(),
            "Build-source mismatch or output exists")
    rows, references = [], {}
    with tempfile.TemporaryDirectory(prefix="alr-c93-") as d:
        root = Path(d)
        key = "c93-isolated-reader-000000000000000"
        principals = root / "principals.json"
        principals.write_text(json.dumps([{"actor": "reader", "tenant": "default", "api_key": key,
                                           "permissions": ["infer"]}]), encoding="utf8")
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("ALR_")}
        env.update(ALR_BIND_HOST="127.0.0.1", ALR_DATA_DIR=str(root / "data"),
                   ALR_PRINCIPALS=str(principals), ALR_TENANT="default", ALR_CALIBRATION="off",
                   ALR_LEARNING="off", ALR_TEACHER="off", ALR_LOG_LEVEL="error",
                   ALR_MAX_CONCURRENT_REQUESTS="64", ALR_REQUEST_TIMEOUT_MS="10000")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        env["ALR_PORT"] = str(port)
        with (root / "serve.log").open("w+b") as log:
            start = time.perf_counter()
            proc = subprocess.Popen([str(binary), "serve"], cwd=root, env=env, stdout=log, stderr=subprocess.STDOUT)
            try:
                watch = psutil.Process(proc.pid)
                while True:
                    require(proc.poll() is None and time.perf_counter() - start < 30, "Server startup failed")
                    try:
                        with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=1)) as conn:
                            status, _, _ = fetch(conn, key, "/health")
                            if status == 200:
                                break
                    except (OSError, ValueError, http.client.HTTPException):
                        pass
                    time.sleep(.05)
                startup_ms = (time.perf_counter() - start) * 1000
                require(any(c.laddr.port == port and c.status == psutil.CONN_LISTEN
                            for c in watch.net_connections(kind="tcp")), "Socket ownership not verified")
                idle = watch.memory_info().rss
                for capability, raw in WORKLOADS.items():
                    body = dict(raw, consistency="strong")
                    with closing(http.client.HTTPConnection("127.0.0.1", port, timeout=10)) as conn:
                        _, ref = request(conn, key, capability, "rest", body)
                        request(conn, key, capability, "mcp", body, ref)
                    references[capability] = hashlib.sha256(ref.encode()).hexdigest()
                    for transport in ("rest", "mcp"):
                        measure(port, key, capability, transport, body, ref, 1, 16)
                        for clients in (1, 8, 32):
                            row = measure(port, key, capability, transport, body, ref, clients, 160)
                            row["rss_bytes"] = watch.memory_info().rss
                            rows.append(row)
                            print(json.dumps(row), flush=True)
                peak = getattr(watch.memory_info(), "peak_wset", None)
            finally:
                if proc.poll() is None:
                    proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
    require(source_snapshot() == source and sha(binary) == pin, "Inputs changed")
    report = dict(development_only=True, formal_qualification=False, promotion_eligible=False,
                  profile="release", binary_sha256=pin, binary_bytes=binary.stat().st_size,
                  source_snapshot_sha256=source, script_sha256=sha(Path(__file__)),
                  workload_sha256=hashlib.sha256(json.dumps(WORKLOADS,sort_keys=True).encode()).hexdigest(),
                  host=platform.platform(), logical_cpus=os.cpu_count(), startup_ms=startup_ms,
                  idle_rss_bytes=idle, peak_working_set_bytes=peak, rows=rows,
                  reference_digests=references, total_verified=sum(r["verified"] for r in rows),
                  limitations=["Loopback on one host, repeated authored requests, warm fallback only.",
                               "No learned artifact or semantic capability activated; no accuracy gate credit.",
                               "Latency includes transport and response read; throughput includes strict validation.",
                               "A failed assertion aborts without a success report; not a long-duration load test."])
    with a.output.open("x", encoding="utf8") as out:
        json.dump(report, out, indent=2, allow_nan=False)
        out.write("\n")


if __name__ == "__main__":
    main()
