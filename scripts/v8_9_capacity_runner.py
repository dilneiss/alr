"""V8.9 Track E: Compiled Rust Server Saturation & Overload Capacity Campaign.

Starts frozen `alr-serve-minimal.exe`, drives real TCP keep-alive closed-loop and
open-loop saturation using compiled `target/release/examples/v8_9_capacity_bench.exe`,
captures live overload backpressure (`503`/`429`/`408`), measures post-overload recovery,
and outputs `data/audit/v8/v8.9-capacity.json`.
"""

from __future__ import annotations

import argparse
import ctypes
import ctypes.wintypes as w
import hashlib
import http.client
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"
READER_KEY = "v89-cap-reader-000001"
ADMIN_KEY = "v89-cap-admin-0000002"
VALIDATOR_KEY = "v89-cap-val-0000003"
PROMOTER_KEY = "v89-cap-prom-0000004"


class PROCESS_MEMORY_COUNTERS(ctypes.Structure):
    _fields_ = [
        ("cb", w.DWORD),
        ("PageFaultCount", w.DWORD),
        ("PeakWorkingSetSize", ctypes.c_size_t),
        ("WorkingSetSize", ctypes.c_size_t),
        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPagedPoolUsage", ctypes.c_size_t),
        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
        ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
        ("PagefileUsage", ctypes.c_size_t),
        ("PeakPagefileUsage", ctypes.c_size_t),
    ]


def get_rss(proc: subprocess.Popen) -> tuple[int, int]:
    if os.name != "nt" or proc.poll() is not None:
        return 0, 0
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    pmc = PROCESS_MEMORY_COUNTERS()
    pmc.cb = ctypes.sizeof(pmc)
    if psapi.GetProcessMemoryInfo(int(proc._handle), ctypes.byref(pmc), pmc.cb):
        return int(pmc.WorkingSetSize), int(pmc.PeakWorkingSetSize)
    return 0, 0


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def req(port: int, method: str, path: str, key: str | None = None, body: dict | None = None) -> tuple[int, dict]:
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
    hdrs: dict[str, str] = {}
    if key:
        hdrs["Authorization"] = f"Bearer {key}"
    raw_body = None
    if body is not None:
        hdrs["Content-Type"] = "application/json"
        raw_body = json.dumps(body).encode("utf-8")
    conn.request(method, path, body=raw_body, headers=hdrs)
    resp = conn.getresponse()
    raw = resp.read()
    conn.close()
    try:
        parsed = json.loads(raw.decode("utf-8")) if raw else {}
    except ValueError:
        parsed = {}
    return resp.status, parsed


def start_serve(binary: Path, port: int, data_dir: Path, principals: Path, datasets_json: Path, art_a: Path, extra_env: dict[str, str]) -> subprocess.Popen:
    if data_dir.exists():
        shutil.rmtree(data_dir)
    data_dir.mkdir(parents=True, exist_ok=True)
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    shutil.copy2(art_a, inbox / "art_a.alrka")
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(data_dir),
        "ALR_PRINCIPALS": str(principals),
        "ALR_TENANT": "tenant_a",
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_CALIBRATION": "off",
        "ALR_LEARNING": "off",
        "ALR_TEACHER": "off",
        "ALR_CASCADE": "on",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
        "ALR_ARTIFACT_MAX_FAR": "0.50",
        "ALR_EVALUATION_DATASETS": datasets_json.read_text(encoding="utf-8"),
        "ALR_REVOCATION_REQUIRE_AUTHORITY": "false",
        "ALR_RATE_LIMIT_RPS": "0",
        "ALR_MAX_CONCURRENT_REQUESTS": "256",
    })
    for k in ("ALR_API_KEY", "ALR_ARTIFACT_DIR", "ALR_LEARNING_DIR", "ALR_REVOCATION_AUTHORITY_DIR"):
        env.pop(k, None)
    env.update(extra_env)
    proc = subprocess.Popen([str(binary)], env=env, cwd=str(ROOT), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.time() + 15.0
    while time.time() < deadline:
        if proc.poll() is not None:
            o, e = proc.communicate(timeout=5)
            raise RuntimeError(f"early exit rc={proc.returncode}: {e}\n{o}")
        try:
            st, _ = req(port, "GET", "/ready")
            if st == 200:
                s1, b1 = req(port, "POST", "/v1/artifacts/import", ADMIN_KEY, {"path": "art_a.alrka", "artifact_id": "cap-a"})
                s2, b2 = req(port, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {"artifact_id": "cap-a"})
                s3, b3 = req(port, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": "cap-a"})
                if s1 != 200 or s2 != 200 or s3 != 200:
                    raise RuntimeError(f"cap-a activation failed: {s1}/{s2}/{s3}: {b1} {b2} {b3}")
                req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
                return proc
        except OSError:
            time.sleep(0.05)
    stop_serve(proc)
    raise RuntimeError("startup timeout")


def stop_serve(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.communicate(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        proc.communicate(timeout=5)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target" / "v89-frozen" / "alr-serve-minimal.exe"))
    parser.add_argument("--bench-bin", default=str(ROOT / "target" / "release" / "examples" / "v8_9_capacity_bench.exe"))
    parser.add_argument("--out", default=str(AUDIT / "v8.9-capacity.json"))
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    bench_bin = Path(args.bench_bin).resolve()
    if not binary.is_file() or not bench_bin.is_file():
        raise FileNotFoundError(f"missing binary or bench-bin: {binary} / {bench_bin}")

    work = ROOT / "target" / "v89-capacity"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)

    fixtures = work / "fixtures"
    subprocess.run(
        ["cargo", "run", "-p", "alr-serving", "--example", "v8_9_make_fixtures", "--", str(fixtures)],
        cwd=str(ROOT),
        check=True,
    )
    datasets_json = fixtures / "datasets.json"
    art_a = fixtures / "art_a.alrka"

    principals = work / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "admin", "tenant": "tenant_a", "api_key": ADMIN_KEY, "permissions": ["infer", "admin"]},
        {"actor": "validator", "tenant": "tenant_a", "api_key": VALIDATOR_KEY, "permissions": ["infer", "validate"]},
        {"actor": "promoter", "tenant": "tenant_a", "api_key": PROMOTER_KEY, "permissions": ["infer", "promote"]},
        {"actor": "reader", "tenant": "tenant_a", "api_key": READER_KEY, "permissions": ["infer"]},
    ]), encoding="utf-8")

    # Scenario 1: Default concurrency envelope (`ALR_MAX_CONCURRENT_REQUESTS=256`, T2 + T0 escalation up to 768 concurrent tasks & 50k RPS)
    port1 = 4030
    proc1 = start_serve(binary, port1, work / "s1", principals, datasets_json, art_a, {"ALR_MAX_CONCURRENT_REQUESTS": "256"})
    out1 = work / "bench_default.json"
    try:
        subprocess.run(
            [
                str(bench_bin),
                "--addr", f"127.0.0.1:{port1}",
                "--api-key", READER_KEY,
                "--path", "/v1/cascade/decide",
                "--mode", "suite",
                "--duration", "4",
                "--concurrencies", "16,64,128,256,384,512",
                "--rates", "10000,25000,40000,60000",
                "--out", str(out1),
            ],
            check=True,
        )
        rss1_cur, rss1_peak = get_rss(proc1)
        st_rec1, _ = req(port1, "GET", "/ready")
        st_dec1, b_dec1 = req(port1, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
    finally:
        stop_serve(proc1)

    # Scenario 2: Backpressure / Saturation Guard Verification (`ALR_MAX_CONCURRENT_REQUESTS=32` + `ALR_RATE_LIMIT_RPS=8000`) -> verifies real HTTP 503 & 429 & clean recovery!
    port2 = 4031
    proc2 = start_serve(binary, port2, work / "s2", principals, datasets_json, art_a, {"ALR_MAX_CONCURRENT_REQUESTS": "32", "ALR_RATE_LIMIT_RPS": "8000"})
    out2 = work / "bench_backpressure.json"
    try:
        subprocess.run(
            [
                str(bench_bin),
                "--addr", f"127.0.0.1:{port2}",
                "--api-key", READER_KEY,
                "--path", "/v1/artifacts/decide",
                "--mode", "closed",
                "--duration", "4",
                "--concurrencies", "32,96,256",
                "--out", str(out2),
            ],
            check=True,
        )
        time.sleep(1.1)  # let 1s rate window reset cleanly
        rss2_cur, rss2_peak = get_rss(proc2)
        st_rec2, _ = req(port2, "GET", "/ready")
        st_dec2, b_dec2 = req(port2, "POST", "/v1/artifacts/decide", READER_KEY, {"text": "refund please"})
    finally:
        stop_serve(proc2)

    b1 = json.loads(out1.read_text(encoding="utf-8"))
    b2 = json.loads(out2.read_text(encoding="utf-8"))

    max_rps_200 = max((p.get("achieved_rps_200", 0.0) for p in b1["results"]), default=0.0)
    bp_503_or_429 = sum(
        v
        for p in (b1["results"] + b2["results"])
        for k, v in p.get("status_counts", {}).items()
        if k in ("503", "429", "408")
    )

    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "server_binary": str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT) else str(binary),
        "server_binary_sha256": sha256_file(binary),
        "load_client": "rust_tokio_keepalive_bench (target/release/examples/v8_9_capacity_bench.exe)",
        "default_profile_peak_200_rps": max_rps_200,
        "overload_backpressure_responses_observed": bp_503_or_429,
        "default_profile": {
            "max_concurrent_requests": 256,
            "rate_limit_rps": 0,
            "rss_current_bytes": rss1_cur,
            "rss_peak_bytes": rss1_peak,
            "post_overload_recovery_ok": st_rec1 == 200 and st_dec1 == 200 and b_dec1.get("action_authorized") is False,
            "points": b1["results"],
        },
        "backpressure_saturation_profile": {
            "max_concurrent_requests": 32,
            "rate_limit_rps": 8000,
            "rss_current_bytes": rss2_cur,
            "rss_peak_bytes": rss2_peak,
            "post_overload_recovery_ok": st_rec2 == 200 and st_dec2 == 200 and b_dec2.get("action_authorized") is False,
            "points": b2["results"],
        },
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({
        "peak_200_rps": max_rps_200,
        "backpressure_responses": bp_503_or_429,
        "recovery_default": report["default_profile"]["post_overload_recovery_ok"],
        "recovery_backpressure": report["backpressure_saturation_profile"]["post_overload_recovery_ok"],
    }, indent=2))
    return 0 if (bp_503_or_429 > 0 and report["default_profile"]["post_overload_recovery_ok"] and report["backpressure_saturation_profile"]["post_overload_recovery_ok"]) else 1


if __name__ == "__main__":
    raise SystemExit(main())
