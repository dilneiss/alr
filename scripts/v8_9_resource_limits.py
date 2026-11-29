"""V8.9 Track F: OS-Enforced Resource Limit Verification via Windows Job Objects.

Launches frozen `alr-serve-minimal.exe` and `alr-serve-semantic.exe` inside Win32 Job Objects
with hard OS memory limits (`JobObjectExtendedLimitInformation`) and CPU hard caps
(`JobObjectCpuRateControlInformation`), executing warmup + live inference requests and
measuring OS-reported `PeakProcessMemoryUsed`, `PeakJobMemoryUsed`, latencies, and behavior
when limits are tight vs nominal.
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
READER_KEY = "v89-reslim-reader-000001"
ADMIN_KEY = "v89-reslim-admin-0000002"
VALIDATOR_KEY = "v89-reslim-val-0000003"
PROMOTER_KEY = "v89-reslim-prom-0000004"

JOB_OBJECT_LIMIT_PROCESS_MEMORY = 0x100
JOB_OBJECT_LIMIT_JOB_MEMORY = 0x200
JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x2000
JOB_OBJECT_CPU_RATE_CONTROL_ENABLE = 0x1
JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP = 0x4


class IO_COUNTERS(ctypes.Structure):
    _fields_ = [
        ("ReadOperationCount", ctypes.c_uint64),
        ("WriteOperationCount", ctypes.c_uint64),
        ("OtherOperationCount", ctypes.c_uint64),
        ("ReadTransferCount", ctypes.c_uint64),
        ("WriteTransferCount", ctypes.c_uint64),
        ("OtherTransferCount", ctypes.c_uint64),
    ]


class JOBOBJECT_BASIC_LIMIT_INFORMATION(ctypes.Structure):
    _fields_ = [
        ("PerProcessUserTimeLimit", ctypes.c_int64),
        ("PerJobUserTimeLimit", ctypes.c_int64),
        ("LimitFlags", w.DWORD),
        ("MinimumWorkingSetSize", ctypes.c_size_t),
        ("MaximumWorkingSetSize", ctypes.c_size_t),
        ("ActiveProcessLimit", w.DWORD),
        ("Affinity", ctypes.c_size_t),
        ("PriorityClass", w.DWORD),
        ("SchedulingClass", w.DWORD),
    ]


class JOBOBJECT_EXTENDED_LIMIT_INFORMATION(ctypes.Structure):
    _fields_ = [
        ("BasicLimitInformation", JOBOBJECT_BASIC_LIMIT_INFORMATION),
        ("IoInfo", IO_COUNTERS),
        ("ProcessMemoryLimit", ctypes.c_size_t),
        ("JobMemoryLimit", ctypes.c_size_t),
        ("PeakProcessMemoryUsed", ctypes.c_size_t),
        ("PeakJobMemoryUsed", ctypes.c_size_t),
    ]


class JOBOBJECT_CPU_RATE_CONTROL_INFORMATION(ctypes.Structure):
    _fields_ = [("ControlFlags", w.DWORD), ("CpuRate", w.DWORD)]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def req(port: int, method: str, path: str, key: str | None = None, body: dict | None = None) -> tuple[int, dict, float]:
    t0 = time.perf_counter()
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
    dt_ms = (time.perf_counter() - t0) * 1000.0
    try:
        parsed = json.loads(raw.decode("utf-8")) if raw else {}
    except ValueError:
        parsed = {}
    return resp.status, parsed, dt_ms


def run_job_profile(
    label: str,
    binary: Path,
    port: int,
    work_dir: Path,
    principals: Path,
    datasets_json: Path,
    art_a: Path,
    mem_limit_mib: int,
    cpu_pct: int | None,
    semantic: bool,
) -> dict:
    if work_dir.exists():
        shutil.rmtree(work_dir)
    work_dir.mkdir(parents=True, exist_ok=True)
    inbox = work_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    shutil.copy2(art_a, inbox / "art_a.alrka")

    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    job = k32.CreateJobObjectW(None, None)
    if not job:
        raise OSError(f"CreateJobObjectW failed: {ctypes.get_last_error()}")

    limit_bytes = mem_limit_mib * 1024 * 1024
    ext = JOBOBJECT_EXTENDED_LIMIT_INFORMATION()
    ext.BasicLimitInformation.LimitFlags = (
        JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    )
    ext.ProcessMemoryLimit = limit_bytes
    ext.JobMemoryLimit = limit_bytes
    if not k32.SetInformationJobObject(job, 9, ctypes.byref(ext), ctypes.sizeof(ext)):
        err = ctypes.get_last_error()
        k32.CloseHandle(job)
        raise OSError(f"SetInformationJobObject(memory) failed: {err}")

    if cpu_pct is not None:
        cpu = JOBOBJECT_CPU_RATE_CONTROL_INFORMATION()
        cpu.ControlFlags = JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP
        cpu.CpuRate = int(cpu_pct * 100)
        if not k32.SetInformationJobObject(job, 15, ctypes.byref(cpu), ctypes.sizeof(cpu)):
            err = ctypes.get_last_error()
            k32.CloseHandle(job)
            raise OSError(f"SetInformationJobObject(cpu) failed: {err}")

    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(work_dir),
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
    })
    for k in ("ALR_API_KEY", "ALR_ARTIFACT_DIR", "ALR_LEARNING_DIR", "ALR_REVOCATION_AUTHORITY_DIR", "ALR_SEMANTIC_ESCALATION"):
        env.pop(k, None)
    if semantic:
        env["ALR_SEMANTIC_MODEL"] = "e5-small-int8"
        env["ALR_SEMANTIC_THREADS"] = "2"
        env["ALR_SEMANTIC_SESSIONS"] = "1"
        env["ALR_SEMANTIC_ESCALATION"] = "on"

    proc = subprocess.Popen(
        [str(binary)],
        env=env,
        cwd=str(ROOT),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    proc_handle = int(proc._handle)
    if not k32.AssignProcessToJobObject(job, proc_handle):
        err = ctypes.get_last_error()
        proc.kill()
        k32.CloseHandle(job)
        raise OSError(f"AssignProcessToJobObject failed: {err}")

    ready = False
    early_exit_rc = None
    stderr_snippet = ""
    latencies: list[float] = []
    ok_requests = 0
    total_requests = 0
    semantic_embed_ok = None

    try:
        deadline = time.time() + 15.0
        while time.time() < deadline:
            if proc.poll() is not None:
                early_exit_rc = proc.returncode
                _, err_txt = proc.communicate(timeout=5)
                stderr_snippet = err_txt.strip()[:400]
                break
            try:
                st, _, _ = req(port, "GET", "/health")
                if st == 200:
                    ready = True
                    break
            except OSError:
                time.sleep(0.05)

        if ready:
            s1, _, _ = req(port, "POST", "/v1/artifacts/import", ADMIN_KEY, {"path": "art_a.alrka", "artifact_id": "art-a"})
            s2, _, _ = req(port, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {"artifact_id": "art-a"})
            s3, _, _ = req(port, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": "art-a"})
            if s1 != 200 or s2 != 200 or s3 != 200:
                raise RuntimeError(f"art-a promotion failed in {label}: {s1}/{s2}/{s3}")

            for _ in range(200):
                if proc.poll() is not None:
                    early_exit_rc = proc.returncode
                    break
                total_requests += 1
                try:
                    st, _, dt = req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
                    if st == 200:
                        ok_requests += 1
                        latencies.append(dt)
                except OSError:
                    break

            if semantic and proc.poll() is None:
                try:
                    st_e, _, dt_e = req(port, "POST", "/v1/semantic/embed", READER_KEY, {"text": "refund my card payment", "mode": "query"})
                    semantic_embed_ok = (st_e == 200)
                    if semantic_embed_ok:
                        latencies.append(dt_e)
                except OSError:
                    semantic_embed_ok = False
                    if proc.poll() is not None:
                        early_exit_rc = proc.returncode

        q_out = JOBOBJECT_EXTENDED_LIMIT_INFORMATION()
        ret = w.DWORD()
        k32.QueryInformationJobObject(job, 9, ctypes.byref(q_out), ctypes.sizeof(q_out), ctypes.byref(ret))
    finally:
        if proc.poll() is None:
            proc.terminate()
            try:
                proc.communicate(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.communicate(timeout=5)
        k32.CloseHandle(job)

    latencies.sort()
    pct = lambda q: round(latencies[int((len(latencies) - 1) * q)], 3) if latencies else None
    peak_proc = q_out.PeakProcessMemoryUsed
    return {
        "profile": label,
        "binary": str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT) else str(binary),
        "binary_sha256": sha256_file(binary),
        "mem_limit_mib": mem_limit_mib,
        "mem_limit_bytes": limit_bytes,
        "cpu_hard_cap_pct": cpu_pct,
        "os_enforcement": "win32_job_object_extended_limit_and_cpu_rate_control",
        "startup_ready": ready,
        "early_exit_rc": early_exit_rc,
        "stderr_snippet": stderr_snippet or None,
        "requests_sent": total_requests,
        "requests_ok_200": ok_requests,
        "semantic_embed_ok": semantic_embed_ok,
        "peak_process_memory_bytes": peak_proc,
        "peak_process_memory_mib": round(peak_proc / (1024 * 1024), 3),
        "peak_job_memory_bytes": q_out.PeakJobMemoryUsed,
        "within_limit": peak_proc <= limit_bytes if early_exit_rc is None else False,
        "latency_ms": {"p50": pct(0.50), "p99": pct(0.99)},
    }


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--minimal",
        default=str(ROOT / "target" / "v89-frozen" / "alr-serve-minimal.exe"),
    )
    parser.add_argument(
        "--semantic",
        default=str(ROOT / "target" / "v89-frozen" / "alr-serve-semantic.exe"),
    )
    parser.add_argument("--out", default=str(AUDIT / "v8.9-resource-limits.json"))
    args = parser.parse_args()

    minimal_bin = Path(args.minimal).resolve()
    semantic_bin = Path(args.semantic).resolve()
    work = ROOT / "target" / "v89-resource-limits"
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

    profiles = [
        run_job_profile("minimal_128mib_cpu50", minimal_bin, 3996, work / "p_min_128", principals, datasets_json, art_a, 128, 50, False),
        run_job_profile("minimal_256mib_cpu100", minimal_bin, 3997, work / "p_min_256", principals, datasets_json, art_a, 256, None, False),
        run_job_profile("minimal_512mib_nominal", minimal_bin, 3998, work / "p_min_512", principals, datasets_json, art_a, 512, None, False),
        run_job_profile("semantic_128mib_tight_oom_boundary", semantic_bin, 3999, work / "p_sem_128", principals, datasets_json, art_a, 128, None, True),
        run_job_profile("semantic_512mib_e5_small_int8", semantic_bin, 4000, work / "p_sem_512", principals, datasets_json, art_a, 512, 75, True),
        run_job_profile("semantic_2048mib_nominal", semantic_bin, 4001, work / "p_sem_2048", principals, datasets_json, art_a, 2048, None, True),
    ]

    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "host_os": os.name,
        "cgroups_tested": False,
        "cgroups_block_reason": "Windows host does not provide Linux cgroups v2; OS resource enforcement verified via Win32 Job Objects",
        "profiles": profiles,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({p["profile"]: {"ready": p["startup_ready"], "peak_mib": p["peak_process_memory_mib"], "embed": p["semantic_embed_ok"], "rc": p["early_exit_rc"]} for p in profiles}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
