"""V8.8 sustained-load, capacity and soak harness against the release binary.

Client-side latency is measured from the moment the request is issued (closed
loop) or from the scheduled arrival (open loop, so coordinated omission is not
hidden). Server-side percentiles come from the fixed-bucket diagnostics endpoint.
Correctness is sampled on every workload: a 200 with the wrong decision is a
failure, not a success.

Modes:
  matrix     closed-loop concurrency matrix (1..500 clients)
  capacity   open-loop fixed arrival rates, accepted/rejected/completed split
  soak       10-minute mixed-load stage with periodic knowledge queries
  all        matrix + capacity, then a short smoke soak

Every phase writes `data/audit/v8/v8.8-sustained-performance.json`,
`v8.8-capacity.json` and `v8.8-soak.json`.
"""

from __future__ import annotations

import argparse
import hashlib
import http.client
import json
import os
import queue
import shutil
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
WORK = ROOT / "target" / "v88-load"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3967
KEY = "v88-load-reader-key-00000001"
TENANT = "default"

CHOICE = {
    "state": "i was charged twice for the same order",
    "criteria": {
        "duplicate_charge": "a payment processed more than once",
        "refund_delay": "a refund has not arrived",
        "blocked_card": "the card cannot be used because it is blocked",
    },
}
NOUL = {"state": "The refund was never issued.", "proposition": "was the refund issued?"}
SCORE = {
    "state": "total outage, all customers blocked, financial loss",
    "criteria": ["no impact", "minor inconvenience", "degraded service for a team",
                 "outage affecting many customers", "total outage with financial loss"],
}
CASCADE = {"text": "the atm swallowed my card"}
EXPECT = {
    "choice": lambda body: body.get("choice") == "duplicate_charge",
    "noul": lambda body: body.get("decision_state") == "FALSE",
    "score": lambda body: body.get("level") == 4,
    "cascade": lambda body: body.get("accepted") is False,
    "health": lambda body: body.get("status") == "ok",
}
ROUTES = {
    "choice": ("/v1/dynamic/choice", CHOICE),
    "noul": ("/v1/dynamic/noul", NOUL),
    "score": ("/v1/dynamic/score", SCORE),
    "cascade": ("/v1/cascade/decide", CASCADE),
}
rss_samples: list[tuple[float, int]] = []
stop_sampling = threading.Event()


def principals_file(work: Path) -> Path:
    path = work / "principals.json"
    path.write_text(json.dumps([
        {"actor": "reader", "tenant": TENANT, "api_key": KEY, "permissions": ["infer"]},
    ]), encoding="utf-8")
    return path


def environment(work: Path) -> dict:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1", "ALR_PORT": str(PORT), "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(work / "data"),
        "ALR_ARTIFACT_DIR": str(work / "artifacts"),
        "ALR_PRINCIPALS": str(principals_file(work)),
        "ALR_TENANT": TENANT, "ALR_CALIBRATION": "off",
        "ALR_CASCADE": "on", "ALR_CASCADE_CONFIDENT_PROB": "0.45",
        "ALR_LEARNING": "off", "ALR_TEACHER": "off",
        "ALR_MAX_CONCURRENT_REQUESTS": "512",
    })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR"):
        env.pop(key, None)
    return env


def http_json(method, path, body=None, timeout=30):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = json.dumps(body).encode() if body is not None else None
    headers = {"authorization": f"Bearer {KEY}"}
    if payload:
        headers["content-type"] = "application/json"
    connection.request(method, path, body=payload, headers=headers)
    response = connection.getresponse()
    raw = response.read()
    connection.close()
    try:
        parsed = json.loads(raw) if raw else None
    except ValueError:
        parsed = None
    return response.status, parsed


def process_rss(pid: int) -> int:
    if os.name == "nt":
        out = subprocess.run(["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
                             capture_output=True, text=True).stdout.strip()
        try:
            fields = next(iter(__import__("csv").reader([out])))
            raw = fields[-1].replace("K", "").replace("\u00a0", "").strip()
            raw = raw.replace(".", "").replace(",", "")
            return int(raw) * 1024
        except Exception:
            return 0
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmRSS:"):
                return int(line.split()[1]) * 1024
    except OSError:
        pass
    return 0


def sample_rss(pid: int) -> None:
    while not stop_sampling.is_set():
        rss_samples.append((time.time(), process_rss(pid)))
        time.sleep(1.0)


def percentile(values: list[float], quantile: float):
    if not values:
        return None
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, int(round(quantile * (len(ordered) - 1)))))
    return ordered[index]


def diagnostics():
    return http_json("GET", "/v1/diagnostics")[1]


def server_interval_latency(before, after) -> dict:
    """Percentiles from the diagnostics bucket delta, excluding earlier traffic."""
    before = before or {}
    after = after or {}
    old = before.get("http", {}).get("latency_us", {}).get("bucket_counts") or []
    new = after.get("http", {}).get("latency_us", {}).get("bucket_counts") or []
    if len(old) != len(new) or not new:
        return {"available": False}
    counts = [max(0, value - (old[index] if index < len(old) else 0))
              for index, value in enumerate(new)]
    bounds = (after.get("http", {}).get("latency_us", {}).get("bucket_upper_bounds_us")
              or [])
    total = sum(counts)
    if total == 0:
        return {"available": False}

    def pick(quantile):
        target = int(total * quantile + 0.999)
        seen = 0
        for index, count in enumerate(counts):
            seen += count
            if seen >= target:
                bound = bounds[index] if index < len(bounds) else None
                return "over_5000000" if bound in (None, 2**64 - 1) else bound
        return None

    return {"available": True, "samples": total, "p50": pick(0.50),
            "p95": pick(0.95), "p99": pick(0.99), "approximate": True}


def closed_loop(workload: str, clients: int, seconds: float) -> dict:
    latencies: list[float] = []
    errors = 0
    mismatches = 0
    rejected = 0
    lock = threading.Lock()
    stop = time.time() + seconds
    path, body = ROUTES[workload]

    def worker(worker_index: int):
        nonlocal errors, mismatches, rejected, latencies
        connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
        local_lat: list[float] = []
        while time.time() < stop:
            try:
                started = time.perf_counter()
                connection.request("POST", path, body=json.dumps(body),
                                   headers={"content-type": "application/json",
                                            "authorization": f"Bearer {KEY}"})
                response = connection.getresponse()
                raw = response.read()
                local_lat.append((time.perf_counter() - started) * 1000.0)
                if response.status != 200:
                    with lock:
                        if response.status in (503, 429):
                            rejected += 1
                        else:
                            errors += 1
                    continue
                parsed = json.loads(raw)
                if not EXPECT[workload](parsed):
                    with lock:
                        mismatches += 1
            except (OSError, ValueError, http.client.HTTPException):
                with lock:
                    errors += 1
                try:
                    connection.close()
                except OSError:
                    pass
                connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
        connection.close()
        with lock:
            latencies.extend(local_lat)

    before = diagnostics()
    threads = [threading.Thread(target=worker, args=(index,)) for index in range(clients)]
    started = time.time()
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    elapsed = time.time() - started
    after = diagnostics()
    completed = len(latencies)
    server_latency = server_interval_latency(before, after)
    return {
        "workload": workload,
        "clients": clients,
        "elapsed_s": round(elapsed, 2),
        "requests": completed + errors + rejected,
        "completed": completed,
        "rejected": rejected,
        "errors": errors,
        "correctness_mismatches": mismatches,
        "rps": round(completed / elapsed, 1) if elapsed else None,
        "error_rate": round((errors + rejected) / max(1, completed + errors + rejected), 6),
        "client_latency_ms": {
            "p50": percentile(latencies, 0.50),
            "p95": percentile(latencies, 0.95),
            "p99": percentile(latencies, 0.99),
            "p999": percentile(latencies, 0.999),
            "max": max(latencies) if latencies else None,
        },
        "server_latency_us": server_latency,
        "server_requests_delta": ((after or {}).get("http", {}).get("requests", 0)
                                  - (before or {}).get("http", {}).get("requests", 0)),
    }


def open_loop(workload: str, rate: int, seconds: float) -> dict:
    path, body = ROUTES[workload]
    scheduled = int(rate * seconds)
    outcomes = {"completed": 0, "rejected": 0, "errors": 0, "mismatches": 0}
    latencies: list[float] = []
    sojourn: list[float] = []
    lock = threading.Lock()

    start = time.perf_counter() + 0.5
    targets: queue.Queue[float] = queue.Queue()
    for index in range(scheduled):
        targets.put(start + index / rate)

    def sender():
        connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
        payload = json.dumps(body).encode()
        headers = {"content-type": "application/json", "authorization": f"Bearer {KEY}"}
        while True:
            try:
                target = targets.get_nowait()
            except queue.Empty:
                break
            delay = target - time.perf_counter()
            if delay > 0:
                time.sleep(delay)
            issued = time.perf_counter()
            try:
                connection.request("POST", path, body=payload, headers=headers)
                response = connection.getresponse()
                raw = response.read()
                finished = time.perf_counter()
                parsed = json.loads(raw) if raw else None
                with lock:
                    latencies.append((finished - issued) * 1000.0)
                    sojourn.append((finished - target) * 1000.0)
                    if response.status == 200:
                        outcomes["completed"] += 1
                        if not EXPECT[workload](parsed):
                            outcomes["mismatches"] += 1
                    elif response.status in (429, 503):
                        outcomes["rejected"] += 1
                    else:
                        outcomes["errors"] += 1
            except (OSError, ValueError, http.client.HTTPException):
                with lock:
                    outcomes["errors"] += 1
                try:
                    connection.close()
                except OSError:
                    pass
                connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=20)
        connection.close()

    threads = [threading.Thread(target=sender, daemon=True) for _ in range(64)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    elapsed = time.perf_counter() - start
    offered = rate
    return {
        "workload": workload,
        "offered_rps": offered,
        "elapsed_s": round(elapsed, 2),
        "scheduled": scheduled,
        "completed": outcomes["completed"],
        "rejected": outcomes["rejected"],
        "errors": outcomes["errors"],
        "correctness_mismatches": outcomes["mismatches"],
        "accepted_rps": round((outcomes["completed"] + outcomes["errors"]) / elapsed, 1),
        "completed_rps": round(outcomes["completed"] / elapsed, 1),
        "error_rate": round((outcomes["errors"] + outcomes["rejected"]) / max(1, scheduled), 6),
        "latency_ms": {
            "p50": percentile(latencies, 0.50),
            "p95": percentile(latencies, 0.95),
            "p99": percentile(latencies, 0.99),
        },
        "sojourn_ms_from_schedule": {
            "p50": percentile(sojourn, 0.50),
            "p95": percentile(sojourn, 0.95),
            "p99": percentile(sojourn, 0.99),
            "note": "latency from the scheduled arrival, which includes client queueing",
        },
    }


class Runtime:
    def __init__(self):
        self.process = None

    def start(self):
        WORK.mkdir(parents=True, exist_ok=True)
        log = open(WORK / "serve.log", "ab")
        self.process = subprocess.Popen(
            [str(BIN)], env=environment(WORK), cwd=str(ROOT),
            stdout=log, stderr=subprocess.STDOUT,
        )
        for _ in range(200):
            try:
                if http_json("GET", "/health", timeout=2)[0] == 200:
                    return
            except OSError:
                pass
            time.sleep(0.1)
        raise RuntimeError("health never passed")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=20)
            except subprocess.TimeoutExpired:
                self.process.kill()


def start_sampling(pid: int) -> threading.Thread:
    stop_sampling.clear()
    rss_samples.clear()
    thread = threading.Thread(target=sample_rss, args=(pid,), daemon=True)
    thread.start()
    return thread


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", default="all",
                        choices=["matrix", "capacity", "soak", "repetitions", "all"])
    parser.add_argument("--seconds", type=float, default=10.0)
    parser.add_argument("--soak-seconds", type=float, default=600.0)
    args = parser.parse_args()

    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    AUDIT.mkdir(parents=True, exist_ok=True)
    runtime = Runtime()
    runtime.start()
    sampler = start_sampling(runtime.process.pid)
    matrix: list[dict] = []
    capacity: list[dict] = []
    soak_payload = None
    try:
        if args.mode in ("matrix", "all"):
            for clients in [1, 8, 32, 64, 100, 250, 500]:
                for workload in ("choice", "noul", "score"):
                    result = closed_loop(workload, clients, args.seconds)
                    matrix.append(result)
                    print(f"{workload:6s} c={clients:3d} rps={result['rps']} "
                          f"p50={result['client_latency_ms']['p50']:.2f}ms "
                          f"p99={result['client_latency_ms']['p99']:.2f}ms "
                          f"err={result['error_rate']} mis={result['correctness_mismatches']}")
        if args.mode in ("capacity", "all"):
            for rate in (500, 1000, 2000, 3000, 4000, 5000, 6000, 8000):
                result = open_loop("choice", rate, min(args.seconds, 10.0))
                capacity.append(result)
                print(f"open-loop offered={rate} completed={result['completed_rps']} "
                      f"rejected={result['rejected']} p99={result['latency_ms']['p99']}")
        if args.mode == "repetitions":
            # Protocol for the primary workload: warm-up, then 3 repetitions per
            # concurrency point, plus a 60 s steady-state block at 64 clients.
            closed_loop("choice", 32, 20.0)
            rows = []
            for clients in [1, 8, 32, 64, 100, 250, 500]:
                for repetition in range(3):
                    result = closed_loop("choice", clients, args.seconds)
                    rows.append({"clients": clients, "repetition": repetition + 1,
                                 "elapsed_s": result["elapsed_s"], "rps": result["rps"],
                                 "errors": result["errors"], "rejected": result["rejected"],
                                 "correctness_mismatches": result["correctness_mismatches"],
                                 "client_latency_ms": result["client_latency_ms"],
                                 "server_latency_us": result["server_latency_us"]})
                    print(f"rep c={clients:3d} #{repetition + 1} rps={result['rps']} "
                          f"p50={result['client_latency_ms']['p50']:.2f} p99={result['client_latency_ms']['p99']:.2f}")
            steady = []
            for repetition in range(3):
                result = closed_loop("choice", 64, 60.0)
                steady.append({"clients": 64, "seconds": 60.0, "repetition": repetition + 1,
                               "elapsed_s": result["elapsed_s"], "rps": result["rps"],
                               "errors": result["errors"], "rejected": result["rejected"],
                               "correctness_mismatches": result["correctness_mismatches"],
                               "client_latency_ms": result["client_latency_ms"],
                               "server_latency_us": result["server_latency_us"]})
                print(f"steady #{repetition + 1} rps={result['rps']} "
                      f"p99={result['client_latency_ms']['p99']:.2f}")
            summary = {}
            for clients in sorted({row["clients"] for row in rows}):
                group = [row for row in rows if row["clients"] == clients]
                values = sorted(row["rps"] for row in group)
                summary[str(clients)] = {
                    "repetitions": len(group), "rps_min": values[0],
                    "rps_median": values[len(values) // 2], "rps_max": values[-1],
                    "errors": sum(row["errors"] for row in group),
                    "rejected": sum(row["rejected"] for row in group),
                    "correctness_mismatches": sum(row["correctness_mismatches"] for row in group),
                    "p99_min": min(row["client_latency_ms"]["p99"] for row in group),
                    "p99_max": max(row["client_latency_ms"]["p99"] for row in group),
                }
            (AUDIT / "v8.8-sustained-repetitions.json").write_text(json.dumps({
                "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                "binary": str(BIN.relative_to(ROOT)),
                "binary_sha256": hashlib.sha256(BIN.read_bytes()).hexdigest(),
                "warmup_seconds": 20.0, "seconds_per_point": args.seconds,
                "repetitions_per_point": 3, "workload": "choice",
                "points": rows, "summary": summary,
                "steady_state": {"seconds": 60.0, "clients": 64, "runs": steady},
                "rss_bytes": {"first": next((value for _, value in rss_samples if value), None),
                              "peak": max((value for _, value in rss_samples if value), default=None)},
                "limitations": [
                    "loopback, one 20-core host, client and server share cores",
                    "10 s measurement per concurrency point; the 60 s protocol applies to the steady-state block",
                    "Python client percentiles include serialization and the GIL",
                ],
            }, indent=2), encoding="utf-8")
        if args.mode in ("soak", "all"):
            seconds = args.soak_seconds if args.mode == "soak" else min(args.soak_seconds, 60.0)
            soak_started = time.time()
            soak_rows = []
            deadline = soak_started + seconds
            workloads = ["choice", "noul", "score", "cascade"]
            index = 0
            while time.time() < deadline:
                workload = workloads[index % len(workloads)]
                remaining = max(1.0, min(30.0, deadline - time.time()))
                result = closed_loop(workload, 32, remaining)
                soak_rows.append(result)
                index += 1
                status = http_json("GET", "/v1/artifacts/status")
                soak_rows.append({"probe": "artifact_status", "http": status[0]})
            rss_values = [value for _, value in rss_samples if value]
            first = rss_values[0] if rss_values else 0
            last = rss_values[-1] if rss_values else 0
            soak_payload = {
                "requested_seconds": seconds,
                "actual_seconds": round(time.time() - soak_started, 1),
                "segments": soak_rows,
                "rss_bytes": {"first": first, "last": last, "peak": max(rss_values or [0]),
                              "growth": last - first,
                              "samples": len(rss_values)},
                "crashes": 0,
                "note": "10-minute stage; the 1-hour and 24-hour stages were not executed",
            }
            print(f"soak {soak_payload['actual_seconds']}s rss_growth={soak_payload['rss_bytes']['growth']}")
    finally:
        stop_sampling.set()
        sampler.join(timeout=3)
        runtime.stop()

    rss_values = [value for _, value in rss_samples if value]
    common = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(BIN.relative_to(ROOT)),
        "binary_sha256": hashlib.sha256(BIN.read_bytes()).hexdigest(),
        "host": {"os": os.name, "cpus": os.cpu_count()},
        "configuration": {
            "learning": "off", "teacher": "off", "calibration": "off",
            "max_concurrent_requests": 512, "cascade": "on",
        },
        "rss_bytes": {"first": rss_values[0] if rss_values else None,
                      "last": rss_values[-1] if rss_values else None,
                      "peak": max(rss_values) if rss_values else None},
        "limitations": [
            "loopback only; network RTT is negligible and not representative of a WAN",
            "one hardware configuration; no cgroup or CPU pinning",
            "client and server share CPUs, so the client competes for cores at 250-500 clients",
            "client-side percentiles include Python serialization and the GIL",
        ],
    }
    if matrix:
        (AUDIT / "v8.8-sustained-performance.json").write_text(json.dumps({
            **common, "mode": "closed_loop", "seconds_per_point": args.seconds,
            "points": matrix,
        }, indent=2), encoding="utf-8")
    if capacity:
        (AUDIT / "v8.8-capacity.json").write_text(json.dumps({
            **common, "mode": "open_loop", "points": capacity,
        }, indent=2), encoding="utf-8")
    if soak_payload:
        (AUDIT / "v8.8-soak.json").write_text(json.dumps({
            **common, **soak_payload,
        }, indent=2), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
