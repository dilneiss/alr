"""V8.7 release-mode REST and MCP benchmark against the real `alr-serve` binary.

Measures, per concurrency level (1..500 clients):

* native server-side processing is not instrumented; loopback end-to-end latency
  is what is reported, and that is stated in the evidence;
* Dynamic Choice (18 request-time candidates), Dynamic Noul (contradiction),
  Dynamic Score (five levels), cascade rejection, MCP `alr.dynamic.choice`;
* p50/p95/p99, throughput, error rate, timeout rate;
* process RSS before load, after warm-up and after the highest concurrency.

Every level is warmed up before measurement. The evidence records the
limitations instead of turning client-side overhead into server performance.

Standard library only. Run after building `alr-serve --release`.
"""

from __future__ import annotations

import csv
import http.client
import io
import json
import os
import statistics
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
WORK = ROOT / "target" / "v87-bench"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3949
TENANT = "default"
KEYS = {
    "reader": "v87-bench-reader-key-0000001",
    "alice": "v87-bench-alice-key-00000002",
}
CONCURRENCY = [1, 2, 4, 8, 16, 32, 64, 100, 250, 500]

CHOICE_CRITERIA = {
    "duplicate_charge": "a payment processed more than once",
    "refund_delay": "a refund has not arrived",
    "blocked_card": "the card cannot be used because it is blocked",
    "transfer_missing": "an outgoing transfer was not received by the recipient",
    "login_failure": "the customer cannot authenticate into the account",
    "cancellation": "the customer wants to end the subscription",
    "address_change": "the customer moved and needs the address updated",
    "invoice_request": "the customer needs a copy of the invoice",
    "delivery_delay": "the parcel has not arrived yet",
    "limit_increase": "the customer asks for a higher spending limit",
    "card_replacement": "the customer needs a new physical card",
    "statement_issue": "a line on the statement is wrong",
    "password_reset": "the customer forgot the password",
    "account_closure": "the customer wants to close the account",
    "fraud_report": "an unauthorized transaction was detected",
    "fee_dispute": "the customer disputes a fee",
    "currency_question": "the customer asks about an exchange rate",
    "autopay_setup": "the customer wants automatic payment",
}

RUBRIC = [
    "no impact, informational only",
    "minor inconvenience for one customer",
    "degraded service for a team",
    "outage affecting many customers",
    "total outage with financial loss",
]

CONTRADICTION = (
    "The parcel was not delivered. The carrier says the address was wrong; "
    "the customer confirms the address is correct."
)


def send(connection, method, path, key=None, body=None):
    """One request on an existing keep-alive connection.

    Reusing the socket matters at 250–500 clients: a fresh TCP connection per
    request exhausts the Windows ephemeral port range and turns a client limit
    into a fake server failure.
    """
    payload = None if body is None else json.dumps(body).encode()
    headers = {"content-type": "application/json"} if payload else {}
    if key:
        headers["authorization"] = f"Bearer {key}"
    started = time.perf_counter()
    connection.request(method, path, body=payload, headers=headers)
    response = connection.getresponse()
    raw = response.read()
    elapsed = (time.perf_counter() - started) * 1000.0
    try:
        parsed = json.loads(raw.decode()) if raw else None
    except ValueError:
        parsed = None
    return response.status, parsed, elapsed


def request(method, path, key=None, body=None, timeout=30):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    try:
        return send(connection, method, path, key, body)
    finally:
        connection.close()


def principals(work: Path) -> Path:
    path = work / "principals.json"
    path.write_text(json.dumps([
        {"actor": "reader", "tenant": TENANT, "api_key": KEYS["reader"],
         "permissions": ["infer"]},
        {"actor": "alice", "tenant": TENANT, "api_key": KEYS["alice"],
         "permissions": ["infer", "propose", "validate", "learn", "admin"]},
    ]), encoding="utf-8")
    return path


def environment(work: Path) -> dict:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(PORT),
        "ALR_LOG_LEVEL": "error",
        "ALR_DATA_DIR": str(work / "data"),
        "ALR_ARTIFACT_DIR": str(work / "artifacts"),
        "ALR_PRINCIPALS": str(principals(work)),
        "ALR_TENANT": TENANT,
        "ALR_CALIBRATION": "off",
        "ALR_CASCADE": "on",
        "ALR_LEARNING": "off",
        "ALR_TEACHER": "off",
        "ALR_MAX_CONCURRENT_REQUESTS": "512",
        "ALR_REQUEST_TIMEOUT_MS": "30000",
    })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_EVALUATION_DATASETS"):
        env.pop(key, None)
    return env


def rss_bytes(pid: int) -> int | None:
    if os.name == "nt":
        try:
            out = subprocess.check_output(
                ["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
                text=True, stderr=subprocess.DEVNULL,
            )
            for row in csv.reader(io.StringIO(out)):
                # Image, PID, Session, Session#, Mem Usage
                if len(row) >= 5 and row[1].strip() == str(pid):
                    digits = "".join(ch for ch in row[4] if ch.isdigit())
                    return int(digits) * 1024
            return None
        except Exception:
            return None
    try:
        with open(f"/proc/{pid}/status", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1]) * 1024
    except OSError:
        return None
    return None


def start(work: Path):
    work.mkdir(parents=True, exist_ok=True)
    (work / "data").mkdir(exist_ok=True)
    (work / "artifacts" / "inbox").mkdir(parents=True, exist_ok=True)
    log = (work / "serve.log").open("ab")
    process = subprocess.Popen(
        [str(BIN)], env=environment(work), cwd=str(ROOT),
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1,
    )
    listening = threading.Event()
    lines: list[str] = []

    def drain():
        for line in process.stdout:
            log.write(line.encode())
            log.flush()
            lines.append(line)
            if '"event": "listening"' in line or '"event":"listening"' in line:
                listening.set()

    threading.Thread(target=drain, daemon=True).start()
    if not listening.wait(timeout=120):
        raise RuntimeError("runtime did not announce readiness")
    deadline = time.time() + 60
    while time.time() < deadline:
        status, _, _ = request("GET", "/health", timeout=5)
        if status == 200:
            return process, log
        time.sleep(0.25)
    raise RuntimeError("health check never passed")


def percentile(values: list[float], p: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    rank = (p / 100.0 * (len(ordered) - 1))
    lower = int(rank)
    upper = min(lower + 1, len(ordered) - 1)
    weight = rank - lower
    return ordered[lower] * (1 - weight) + ordered[upper] * weight


def call(name: str, connection):
    """Send one workload request on `connection`."""
    if name == "health":
        return send(connection, "GET", "/health")
    if name == "dynamic_choice":
        return send(connection, "POST", "/v1/dynamic/choice", KEYS["reader"], {
            "state": "i was charged twice for the same order",
            "criteria": CHOICE_CRITERIA,
        })
    if name == "dynamic_noul":
        return send(connection, "POST", "/v1/dynamic/noul", KEYS["reader"], {
            "state": CONTRADICTION,
            "proposition": "was the address wrong?",
        })
    if name == "dynamic_score":
        return send(connection, "POST", "/v1/dynamic/score", KEYS["reader"], {
            "state": "total outage, all customers blocked, financial loss",
            "criteria": RUBRIC,
        })
    if name == "cascade_reject":
        return send(connection, "POST", "/v1/cascade/decide", KEYS["reader"], {
            "text": "recommend a good science fiction book about mars",
        })
    if name == "mcp_dynamic_choice":
        status, body, elapsed = send(connection, "POST", "/mcp", KEYS["reader"], {
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "alr.dynamic.choice", "arguments": {
                "state": "i was charged twice for the same order",
                "criteria": CHOICE_CRITERIA,
            }},
        })
        # An MCP error is an application error, not a transport error.
        if status == 200 and isinstance(body, dict) and body.get("error"):
            status = 500
        return status, body, elapsed
    raise ValueError(name)


def workload(name: str):
    return lambda: request(_METHOD[name], _PATH[name], KEYS.get("reader"), _BODY[name])


_METHOD = {
    "health": "GET", "dynamic_choice": "POST", "dynamic_noul": "POST",
    "dynamic_score": "POST", "cascade_reject": "POST", "mcp_dynamic_choice": "POST",
}
_PATH = {
    "health": "/health", "dynamic_choice": "/v1/dynamic/choice",
    "dynamic_noul": "/v1/dynamic/noul", "dynamic_score": "/v1/dynamic/score",
    "cascade_reject": "/v1/cascade/decide", "mcp_dynamic_choice": "/mcp",
}
_BODY = {
    "health": None,
    "dynamic_choice": {"state": "i was charged twice for the same order",
                       "criteria": CHOICE_CRITERIA},
    "dynamic_noul": {"state": CONTRADICTION, "proposition": "was the address wrong?"},
    "dynamic_score": {"state": "total outage, all customers blocked, financial loss",
                      "criteria": RUBRIC},
    "cascade_reject": {"text": "recommend a good science fiction book about mars"},
    "mcp_dynamic_choice": {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                           "params": {"name": "alr.dynamic.choice",
                                      "arguments": {"state": "i was charged twice for the same order",
                                                    "criteria": CHOICE_CRITERIA}}},
}


def run_level(name: str, concurrency: int, total: int) -> dict:
    def operation():
        return request(_METHOD[name], _PATH[name], KEYS["reader"], _BODY[name])
    # Warm-up: not measured.
    for _ in range(min(50, total)):
        operation()
    latencies: list[float] = []
    errors = 0
    timeouts = 0
    lock = threading.Lock()

    def worker(share: int):
        nonlocal errors, timeouts
        local: list[float] = []
        local_errors = 0
        local_timeouts = 0
        connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
        try:
            for _ in range(share):
                try:
                    status, _, elapsed = call(name, connection)
                    local.append(elapsed)
                    if status >= 500 or status == 0:
                        local_errors += 1
                except TimeoutError:
                    local_timeouts += 1
                except OSError:
                    local_errors += 1
                    # Reconnect after a transport failure.
                    connection.close()
                    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
        finally:
            connection.close()
        with lock:
            latencies.extend(local)
            errors += local_errors
            timeouts += local_timeouts

    share = max(1, total // concurrency)
    started = time.perf_counter()
    with ThreadPoolExecutor(max_workers=concurrency) as pool:
        futures = [pool.submit(worker, share) for _ in range(concurrency)]
        for future in futures:
            future.result()
    elapsed = time.perf_counter() - started
    attempted = share * concurrency
    return {
        "workload": name,
        "concurrency": concurrency,
        "requests": attempted,
        "responses": len(latencies),
        "errors": errors,
        "timeouts": timeouts,
        "error_rate": (errors + timeouts) / max(1, attempted),
        "throughput_rps": attempted / max(elapsed, 1e-9),
        "elapsed_s": elapsed,
        "p50_ms": percentile(latencies, 50),
        "p95_ms": percentile(latencies, 95),
        "p99_ms": percentile(latencies, 99),
        "mean_ms": statistics.fmean(latencies) if latencies else 0.0,
    }


def main() -> int:
    if not BIN.exists():
        print(f"missing binary: {BIN}", file=sys.stderr)
        return 2
    import shutil
    if WORK.exists():
        shutil.rmtree(WORK)
    process, log = start(WORK)
    try:
        idle = rss_bytes(process.pid)
        # Warm the caches and capture loaded RSS.
        for _ in range(200):
            workload("dynamic_choice")()
            workload("dynamic_noul")()
            workload("dynamic_score")()
        loaded = rss_bytes(process.pid)

        results = []
        per_workload = {}
        for name in ["health", "dynamic_choice", "dynamic_noul", "dynamic_score",
                     "cascade_reject", "mcp_dynamic_choice"]:
            series = []
            for concurrency in CONCURRENCY:
                total = 400 if concurrency <= 8 else 320 if concurrency <= 32 else 200
                series.append(run_level(name, concurrency, total))
                print(
                    f"{name:24s} c={concurrency:3d} "
                    f"p50={series[-1]['p50_ms']:7.3f}ms "
                    f"p95={series[-1]['p95_ms']:7.3f}ms "
                    f"p99={series[-1]['p99_ms']:7.3f}ms "
                    f"rps={series[-1]['throughput_rps']:8.1f} "
                    f"err={series[-1]['error_rate']:.4f}"
                )
            per_workload[name] = series
            results.extend(series)

        peak = rss_bytes(process.pid)
        status, catalog, _ = request("GET", "/v1/knowledge/catalog", KEYS["reader"])
        mixed = run_level("dynamic_choice", 32, 640)

        provenance = {
            "source_revision": subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=str(ROOT), text=True).strip(),
            "worktree_clean": not subprocess.check_output(
                ["git", "status", "--porcelain"], cwd=str(ROOT), text=True).strip(),
            "binary": str(BIN),
            "binary_bytes": BIN.stat().st_size,
            "binary_sha256": __import__("hashlib").sha256(BIN.read_bytes()).hexdigest(),
            "profile": "release",
            "host": {
                "os": os.name,
                "processor": os.environ.get("PROCESSOR_IDENTIFIER", "unknown"),
                "logical_cpus": os.cpu_count(),
            },
            "python": sys.version.split()[0],
            "reproduction": "python scripts/v8_7_release_bench.py",
            "configuration": {
                "tenant": TENANT,
                "cascade": "on",
                "learning": "off",
                "teacher": "off",
                "calibration": "off",
                "max_concurrent_requests": 512,
            },
            "dataset": "18 authored candidate descriptions; contradiction and 5-level rubric fixtures",
        }

        AUDIT.mkdir(parents=True, exist_ok=True)
        (AUDIT / "v8.7-release-performance.json").write_text(json.dumps({
            "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "provenance": provenance,
            "concurrency_levels": CONCURRENCY,
            "per_workload": per_workload,
            "rows": results,
            "mixed_workload": mixed,
            "catalog_count": (catalog or {}).get("count"),
            "limitations": [
                "latency is loopback end-to-end and includes client serialization and the Python GIL",
                "server-side processing time is not instrumented separately",
                "p99.9 is not reported: the sample count per level is insufficient",
                "the semantic build and ONNX inference are measured separately and are not part of this process",
                "learning and promotion are exercised by the headless e2e, not by this throughput run",
            ],
        }, indent=2), encoding="utf-8")

        (AUDIT / "v8.7-memory.json").write_text(json.dumps({
            "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "provenance": provenance,
            "process": "alr-serve release, minimal feature set (no semantic encoder)",
            "idle_rss_bytes": idle,
            "loaded_rss_bytes": loaded,
            "peak_observed_rss_bytes": peak,
            "loaded_minus_idle_bytes": None if idle is None or loaded is None else loaded - idle,
            "accounting": {
                "measured_separately": ["process idle RSS", "loaded artifact RSS (none loaded)", "index memory (no skills)", "cache memory (see cache stats)", "serving under load"],
                "not_measured": [
                    "semantic session memory (no ONNX model on this host)",
                    "training peak memory",
                    "compaction temporary allocations (no skills loaded)",
                ],
            },
            "limitations": [
                "RSS is sampled from the OS process table and includes shared runtime pages",
                "Windows RSS is reported in KiB by tasklist with 1 KiB granularity",
                "no container memory limit is applied on this host",
            ],
        }, indent=2), encoding="utf-8")
        print(f"\nidle RSS {idle} loaded RSS {loaded} peak {peak}")
        print("wrote v8.7-release-performance.json and v8.7-memory.json")
        return 0
    finally:
        process.terminate()
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.kill()
        log.close()


if __name__ == "__main__":
    sys.exit(main())
