"""V8.9 Track E: Sustained Learning-Enabled Multi-Capability Soak (600s baseline stage).

Exercises continuous Choice, Dynamic Choice, Dynamic Noul (4-state), Dynamic Score,
observations, reference teacher consultation, feedback, candidate compilation, validation,
promotion, rollback, skill governance, and mid-soak restart against the frozen
`alr-serve-minimal.exe` binary.

Samples RSS, Win32 handle count, disk usage, throughput, errors, and p50/p95/p99
latencies over 10-second intervals, outputting:
- `data/audit/v8/v8.9-learning-soak.json`
- `data/audit/v8/v8.9-sustained-performance.json`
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
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v8"

KEYS = {
    "admin": "v89-soak-admin-key-000001",
    "proposer": "v89-soak-proposer-key-002",
    "validator": "v89-soak-validator-key-03",
    "promoter": "v89-soak-promoter-key-004",
    "revoker": "v89-soak-revoker-key-0005",
    "learner": "v89-soak-learner-key-0006",
    "reader": "v89-soak-reader-key-00007",
}
HMAC_KEY = "v89-soak-hmac-secret-key"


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


def proc_telemetry(proc: subprocess.Popen) -> dict:
    if os.name != "nt" or proc.poll() is not None:
        return {"rss_bytes": 0, "peak_rss_bytes": 0, "handles": 0}
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    pmc = PROCESS_MEMORY_COUNTERS()
    pmc.cb = ctypes.sizeof(pmc)
    rss, peak = 0, 0
    if psapi.GetProcessMemoryInfo(int(proc._handle), ctypes.byref(pmc), pmc.cb):
        rss = int(pmc.WorkingSetSize)
        peak = int(pmc.PeakWorkingSetSize)
    hc = w.DWORD(0)
    handles = int(hc.value) if k32.GetProcessHandleCount(int(proc._handle), ctypes.byref(hc)) else 0
    return {"rss_bytes": rss, "peak_rss_bytes": peak, "handles": handles}


def dir_bytes(path: Path) -> int:
    if not path.exists():
        return 0
    total = 0
    for p in path.rglob("*"):
        try:
            if p.is_file():
                total += p.stat().st_size
        except OSError:
            pass
    return total


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


_tls = threading.local()


def reset_thread_conn() -> None:
    conn = getattr(_tls, "conn", None)
    if conn is not None:
        try:
            conn.close()
        except Exception:
            pass
        _tls.conn = None


def req(port: int, method: str, path: str, role: str | None = None, body: dict | None = None, timeout: float = 15.0) -> tuple[int, dict, float]:
    t0 = time.perf_counter()
    hdrs: dict[str, str] = {"Connection": "keep-alive"}
    if role and KEYS.get(role):
        hdrs["Authorization"] = f"Bearer {KEYS[role]}"
    raw_body = None
    if body is not None:
        hdrs["Content-Type"] = "application/json"
        raw_body = json.dumps(body).encode("utf-8")
    last_exc: Exception | None = None
    for attempt in range(2):
        conn = getattr(_tls, "conn", None)
        if conn is None or conn.port != port or getattr(conn, "timeout", None) != timeout:
            reset_thread_conn()
            conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
            _tls.conn = conn
        try:
            conn.request(method, path, body=raw_body, headers=hdrs)
            resp = conn.getresponse()
            raw = resp.read()
            if resp.will_close:
                reset_thread_conn()
            dt_ms = (time.perf_counter() - t0) * 1000.0
            try:
                parsed = json.loads(raw.decode("utf-8")) if raw else {}
            except ValueError:
                parsed = {}
            return resp.status, parsed, dt_ms
        except (OSError, http.client.HTTPException) as exc:
            last_exc = exc
            reset_thread_conn()
            if attempt == 0:
                continue
            raise
    raise RuntimeError(f"request failed: {last_exc}")


def start_serve(
    binary: Path,
    port: int,
    data_dir: Path,
    principals: Path,
    datasets_json: Path,
    authority_dir: Path,
    ref_corpus: Path,
) -> subprocess.Popen:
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
        "ALR_LEARNING": "on",
        "ALR_LEARNING_BACKGROUND": str(datasets_json.parent / "bg-oob-corpus.jsonl"),
        "ALR_LEARNING_PERSIST_TEXT": "on",
        "ALR_LEARNING_DOMAIN": "banking",
        "ALR_LEARNING_MIN_TRAIN_ROWS": "4",
        "ALR_LEARNING_MIN_VALIDATION_ROWS": "10",
        "ALR_LEARNING_MIN_ACCURACY": "0.40",
        "ALR_LEARNING_MAX_FAR": "0.60",
        "ALR_LEARNING_TARGET_FAR": "0.60",
        "ALR_LEARNING_MIN_COVERAGE": "0.10",
        "ALR_LEARNING_WORKER_MS": "50",
        "ALR_TEACHER": "on",
        "ALR_TEACHER_PROVIDER": "local_reference",
        "ALR_TEACHER_CORPUS": str(ref_corpus),
        "ALR_TEACHER_TENANTS": "tenant_a",
        "ALR_CASCADE": "on",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
        "ALR_ARTIFACT_MAX_FAR": "0.50",
        "ALR_EVALUATION_DATASETS": datasets_json.read_text(encoding="utf-8"),
        "ALR_REVOCATION_AUTHORITY_DIR": str(authority_dir),
        "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
        "ALR_REVOCATION_AUTHORITY_ID": "v89-soak-authority",
        "ALR_REVOCATION_HMAC_KEY": HMAC_KEY,
    })
    for k in ("ALR_API_KEY", "ALR_ARTIFACT_DIR", "ALR_LEARNING_DIR"):
        env.pop(k, None)
    proc = subprocess.Popen([str(binary)], env=env, cwd=str(ROOT), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.time() + 15.0
    while time.time() < deadline:
        if proc.poll() is not None:
            o, e = proc.communicate(timeout=5)
            raise RuntimeError(f"early exit rc={proc.returncode}: {e}\n{o}")
        try:
            st, _, _ = req(port, "GET", "/ready")
            if st == 200:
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


def pct(sorted_vals: list[float], q: float) -> float | None:
    if not sorted_vals:
        return None
    return round(sorted_vals[int((len(sorted_vals) - 1) * q)], 4)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=str(ROOT / "target" / "v89-frozen" / "alr-serve-minimal.exe"))
    parser.add_argument("--duration-secs", type=int, default=600)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--out-soak", default=str(AUDIT / "v8.9-learning-soak.json"))
    parser.add_argument("--out-perf", default=str(AUDIT / "v8.9-sustained-performance.json"))
    args = parser.parse_args()

    binary = Path(args.binary).resolve()
    if not binary.is_file():
        raise FileNotFoundError(f"missing binary: {binary}")

    work = ROOT / "target" / "v89-soak"
    if work.exists():
        shutil.rmtree(work)
    work.mkdir(parents=True, exist_ok=True)

    fixtures = work / "fixtures"
    subprocess.run(
        ["cargo", "run", "-p", "alr-serving", "--example", "v8_9_make_fixtures", "--", str(fixtures)],
        cwd=str(ROOT),
        check=True,
    )
    # Build evaluation datasets JSON combining fixture eval-dataset + V8.5 banking learning-validation + background corpus
    base_ds = json.loads((fixtures / "datasets.json").read_text(encoding="utf-8"))
    val_ds_path = ROOT / "models" / "frozen" / "v8.5" / "evaluation" / "learning-validation.jsonl"
    base_ds.append({
        "dataset_id": "banking",
        "path": str(val_ds_path.resolve()),
        "sha256": sha256_file(val_ds_path),
        "split": "operational_eval",
        "notes": "v8.5 banking learning validation",
    })
    datasets_json = work / "datasets.json"
    datasets_json.write_text(json.dumps(base_ds, indent=2), encoding="utf-8")
    bg_texts = [
        "weather forecast heavy rain tomorrow morning",
        "order pepperoni cheese pizza with extra basil",
        "champion soccer team wins league trophy final",
        "astronomy telescope views distant spiral galaxy",
        "bake chocolate chip cookies at moderate heat",
        "classical symphony orchestra concert ticket",
        "mountain hiking boots waterproof leather trail",
        "fresh roasted espresso beans morning coffee",
        "planting tomato seedlings in spring garden soil",
        "bicycle tire pressure pump repair kit",
        "ocean tides influenced by lunar gravitation",
        "piano sonata practice sheet music beginner",
        "ceramic pottery wheel glazing kiln temperature",
        "migratory birds flying south before winter",
        "stainless steel skillet cooking salmon fillet",
        "history museum ancient marble sculpture gallery",
        "library catalog borrowing science fiction novel",
        "national park pine forest camping tent",
    ]
    (work / "bg-oob-corpus.jsonl").write_text("\n".join(json.dumps({"text": t}) for t in bg_texts) + "\n", encoding="utf-8")
    art_a = fixtures / "art_a.alrka"
    ref_corpus = ROOT / "models" / "frozen" / "v8.5" / "teacher-evidence" / "reference-corpus.jsonl"

    principals = work / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "admin", "tenant": "tenant_a", "api_key": KEYS["admin"], "permissions": ["infer", "admin", "learn", "teach", "propose", "validate", "promote", "revoke"]},
        {"actor": "proposer", "tenant": "tenant_a", "api_key": KEYS["proposer"], "permissions": ["infer", "propose"]},
        {"actor": "validator", "tenant": "tenant_a", "api_key": KEYS["validator"], "permissions": ["infer", "validate"]},
        {"actor": "promoter", "tenant": "tenant_a", "api_key": KEYS["promoter"], "permissions": ["infer", "promote"]},
        {"actor": "revoker", "tenant": "tenant_a", "api_key": KEYS["revoker"], "permissions": ["infer", "revoke"]},
        {"actor": "learner", "tenant": "tenant_a", "api_key": KEYS["learner"], "permissions": ["infer", "learn"], "kind": "human"},
        {"actor": "reader", "tenant": "tenant_a", "api_key": KEYS["reader"], "permissions": ["infer"]},
    ]), encoding="utf-8")

    data_dir = work / "data"
    auth_dir = work / "authority"
    auth_dir.mkdir(parents=True, exist_ok=True)
    port = 4020

    proc_lock = threading.Lock()
    proc_holder = {"proc": start_serve(binary, port, data_dir, principals, datasets_json, auth_dir, ref_corpus), "restarts": 0}

    # Bootstrap artifact + seed enough banking feedback (1 in 5 routes to validation -> 12+ held-out rows)
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    shutil.copy2(art_a, inbox / "art_a.alrka")
    req(port, "POST", "/v1/artifacts/import", "admin", {"path": "art_a.alrka", "artifact_id": "soak-art-a"})
    req(port, "POST", "/v1/artifacts/validate", "validator", {"artifact_id": "soak-art-a"})
    req(port, "POST", "/v1/artifacts/promote", "promoter", {"artifact_id": "soak-art-a"})

    seed_samples = [
        ("the atm swallowed my card", "card_swallowed"),
        ("my debit card is stuck in the atm", "card_swallowed"),
        ("cash point retained my card after withdrawal", "card_swallowed"),
        ("the transfer never arrived in my account", "transfer_not_received"),
        ("my recipient did not get the money i sent", "transfer_not_received"),
        ("an outgoing transfer has not been credited", "transfer_not_received"),
        ("cancel the subscription i started last week", "cancel_subscription"),
        ("please stop recurring subscription billing now", "cancel_subscription"),
    ]
    for i in range(60):
        base_txt, lbl = seed_samples[i % len(seed_samples)]
        so, bo, _ = req(port, "POST", "/v1/learning/observe", "learner", {"text": f"{base_txt} case {i}", "domain": "banking", "local_confidence": 0.2})
        if so == 200 and bo.get("observation_id"):
            sf, _, _ = req(port, "POST", "/v1/learning/feedback", "learner", {"observation_id": bo["observation_id"], "label": lbl, "source": "trusted_operational"})
            if sf != 200:
                raise RuntimeError(f"seed feedback failed: status={sf}")
    learning_dataset_approved = False

    stop_flag = threading.Event()
    pause_flag = threading.Event()
    stats_lock = threading.Lock()
    counters = {
        "cascade_choice": 0,
        "dynamic_choice": 0,
        "dynamic_noul": 0,
        "dynamic_score": 0,
        "observe": 0,
        "feedback": 0,
        "compile_ok": 0,
        "validate_ok": 0,
        "promote_ok": 0,
        "rollback_ok": 0,
        "skill_cycles": 0,
        "unexpected_errors": 0,
        "action_authorized_violations": 0,
    }
    bucket_lats: list[float] = []
    all_lats: list[float] = []

    observe_samples = [
        ("the atm swallowed my card", "card_swallowed"),
        ("my debit card is stuck in the atm", "card_swallowed"),
        ("the transfer never arrived in my account", "transfer_not_received"),
        ("my recipient did not get the money i sent", "transfer_not_received"),
        ("where is my pending bank wire transfer", "transfer_not_received"),
        ("cash point retained my card after withdrawal", "card_swallowed"),
    ]
    noul_samples = [
        ("Audit trail is sealed and verified.", "Audit trail is sealed."),
        ("Audit trail is disabled and never sealed.", "Audit trail is sealed."),
        ("Temperature is 21C today.", "Audit trail is sealed."),
        ("Audit trail is sealed. Secondary auditor reports audit trail is not sealed.", "Audit trail is sealed."),
    ]

    def worker_loop(wid: int) -> None:
        step = wid * 17
        while not stop_flag.is_set():
            if pause_flag.is_set():
                reset_thread_conn()
                time.sleep(0.05)
                continue
            step += 1
            op = step % 10
            try:
                if op in (0, 1, 2):
                    st, b, dt = req(port, "POST", "/v1/cascade/decide", "reader", {"text": "refund please"}, timeout=5.0)
                    key = "cascade_choice"
                elif op in (3, 4):
                    st, b, dt = req(
                        port,
                        "POST",
                        "/v1/dynamic/choice",
                        "reader",
                        {"state": "reset card pin", "criteria": [{"label": "pin_reset", "description": "reset forgot card pin"}, {"label": "card_arrival", "description": "track card delivery"}]},
                        timeout=5.0,
                    )
                    key = "dynamic_choice"
                elif op in (5, 6):
                    s, p = noul_samples[step % len(noul_samples)]
                    st, b, dt = req(port, "POST", "/v1/dynamic/noul", "reader", {"state": s, "proposition": p}, timeout=5.0)
                    key = "dynamic_noul"
                elif op == 7:
                    st, b, dt = req(
                        port,
                        "POST",
                        "/v1/dynamic/score",
                        "reader",
                        {"state": "helpful fast resolution", "criteria": [{"label": "poor", "description": "broken slow"}, {"label": "good", "description": "helpful fast"}]},
                        timeout=5.0,
                    )
                    key = "dynamic_score"
                else:
                    txt, lbl = observe_samples[step % len(observe_samples)]
                    st, b, dt = req(port, "POST", "/v1/learning/observe", "learner", {"text": f"{txt} soak {wid}_{step}", "domain": "banking", "local_confidence": 0.25}, timeout=5.0)
                    key = "observe"
                    if st == 200 and b.get("observation_id") and (step % 2 == 0):
                        st_f, _, _ = req(port, "POST", "/v1/learning/feedback", "learner", {"observation_id": b["observation_id"], "label": lbl, "source": "trusted_operational"}, timeout=5.0)
                        if st_f == 200:
                            with stats_lock:
                                counters["feedback"] += 1
                with stats_lock:
                    if st == 200:
                        counters[key] += 1
                        bucket_lats.append(dt)
                        if len(all_lats) < 250_000:
                            all_lats.append(dt)
                        if b.get("action_authorized") is True:
                            counters["action_authorized_violations"] += 1
                    else:
                        if not pause_flag.is_set():
                            counters["unexpected_errors"] += 1
            except (OSError, http.client.HTTPException):
                reset_thread_conn()
                if not pause_flag.is_set() and not stop_flag.is_set():
                    with stats_lock:
                        counters["unexpected_errors"] += 1
                time.sleep(0.02)

    workers = [threading.Thread(target=worker_loop, args=(i,), daemon=True) for i in range(args.workers)]
    for t in workers:
        t.start()

    # Governance + Telemetry Sampling loop
    samples: list[dict] = []
    lifecycle_events: list[dict] = []
    t0 = time.time()
    next_sample = t0
    next_gov = t0 + (6.0 if args.duration_secs <= 30 else 60.0)
    gov_step = 0
    mid_restart_done = False

    while True:
        now = time.time()
        elapsed = now - t0
        if elapsed >= args.duration_secs:
            break

        if now >= next_sample:
            with proc_lock:
                tel = proc_telemetry(proc_holder["proc"])
            try:
                _, lst, _ = req(port, "GET", "/v1/learning/status", "reader", timeout=5.0)
            except OSError:
                lst = {}
            with stats_lock:
                lats_snap = sorted(bucket_lats)
                bucket_lats.clear()
                total_ops = sum(counters[k] for k in ("cascade_choice", "dynamic_choice", "dynamic_noul", "dynamic_score", "observe"))
                errs = counters["unexpected_errors"]
            samples.append({
                "t_sec": round(elapsed, 2),
                "rss_bytes": tel["rss_bytes"],
                "peak_rss_bytes": tel["peak_rss_bytes"],
                "handles": tel["handles"],
                "data_bytes": dir_bytes(data_dir),
                "ops_total": total_ops,
                "errors_total": errs,
                "bucket_n": len(lats_snap),
                "bucket_p50_ms": pct(lats_snap, 0.50),
                "bucket_p95_ms": pct(lats_snap, 0.95),
                "bucket_p99_ms": pct(lats_snap, 0.99),
                "observations_recorded": (lst.get("service_counters") or {}).get("observations"),
                "teacher_consulted": (lst.get("service_counters") or {}).get("teacher_consultations"),
                "candidates_compiled": (lst.get("service_counters") or {}).get("candidates_built"),
                "learning_generation": lst.get("generation"),
            })
            next_sample = now + min(10.0, max(2.0, args.duration_secs / 30.0))

        # Periodic learning compile/validate/promote/rollback & skill lifecycle
        if now >= next_gov and elapsed < args.duration_secs - 5:
            gov_step += 1
            try:
                # Learning candidate compile -> validate -> promote (-> rollback on alternate steps)
                st_c, bc, _ = req(port, "POST", "/v1/learning/candidates", "proposer", {"domain": "banking"}, timeout=15.0)
                if st_c == 200 and bc.get("candidate_id"):
                    cid = bc["candidate_id"]
                    with stats_lock:
                        counters["compile_ok"] += 1
                    st_v, bv, _ = req(port, "POST", "/v1/learning/validate", "validator", {"candidate_id": cid}, timeout=10.0)
                    if st_v == 200 and bv.get("validated") is not True:
                        req(port, "POST", "/v1/learning/datasets/approve", "admin", {"dataset_id": "learning:banking"}, timeout=10.0)
                        st_v, bv, _ = req(port, "POST", "/v1/learning/validate", "validator", {"candidate_id": cid}, timeout=10.0)
                    if st_v == 200 and bv.get("validated") is True:
                        with stats_lock:
                            counters["validate_ok"] += 1
                        st_p, _, _ = req(port, "POST", "/v1/learning/promote", "promoter", {"candidate_id": cid}, timeout=10.0)
                        if st_p == 200:
                            with stats_lock:
                                counters["promote_ok"] += 1
                            if gov_step % 2 == 0:
                                st_rb, _, _ = req(port, "POST", "/v1/learning/rollback", "admin", timeout=10.0)
                                if st_rb == 200:
                                    with stats_lock:
                                        counters["rollback_ok"] += 1
                # Skill lifecycle propose/validate/promote/revoke
                sid = f"soak-sk-{gov_step}"
                intent_name = f"soak_intent_{gov_step}"
                s1, sb1, _ = req(port, "POST", "/v1/knowledge/proposals", "proposer", {
                    "skill_id": sid,
                    "intent": intent_name,
                    "domain": "support",
                    "examples": [
                        {"text": f"soak token {gov_step} urgent help", "label": intent_name},
                        {"text": f"urgent soak assistance {gov_step}", "label": intent_name},
                        {"text": "order cheese pizza", "label": "other"},
                        {"text": "weather forecast tomorrow", "label": "other"},
                    ],
                    "positive_checks": [f"soak token {gov_step} urgent help", f"urgent soak assistance {gov_step}"],
                    "negative_checks": ["order cheese pizza", "weather forecast tomorrow"],
                })
                sk_ver = int(sb1.get("version", 1))
                s2, _, _ = req(port, "POST", "/v1/knowledge/validate", "validator", {"skill_id": sid, "version": sk_ver})
                s3, _, _ = req(port, "POST", "/v1/knowledge/promote", "promoter", {"skill_id": sid, "version": sk_ver})
                if gov_step % 2 == 1 and s3 == 200:
                    req(port, "POST", "/v1/knowledge/revoke", "revoker", {"skill_id": sid, "reason": "soak rotation"})
                if s1 == 200 and s2 == 200 and s3 == 200:
                    with stats_lock:
                        counters["skill_cycles"] += 1
                lifecycle_events.append({"t_sec": round(elapsed, 2), "step": gov_step, "compile_status": st_c, "compile_detail": bc.get("candidate_id") if st_c == 200 else bc.get("error")})
            except Exception as exc:
                lifecycle_events.append({"t_sec": round(elapsed, 2), "step": gov_step, "error": str(exc)})
            next_gov = now + (8.0 if args.duration_secs <= 30 else 60.0)

        # Mid-soak clean server restart test (at 50% duration)
        if not mid_restart_done and elapsed >= args.duration_secs * 0.5 and args.duration_secs >= 20:
            mid_restart_done = True
            pause_flag.set()
            time.sleep(0.5)
            reset_thread_conn()
            with proc_lock:
                stop_serve(proc_holder["proc"])
                proc_holder["proc"] = start_serve(binary, port, data_dir, principals, datasets_json, auth_dir, ref_corpus)
                proc_holder["restarts"] += 1
            reset_thread_conn()
            st_r, b_r, _ = req(port, "GET", "/v1/artifacts/status", "reader")
            lifecycle_events.append({"t_sec": round(time.time() - t0, 2), "event": "clean_restart", "active_after_restart": b_r.get("active") is not None, "ready": st_r == 200})
            pause_flag.clear()

        time.sleep(0.25)

    stop_flag.set()
    for t in workers:
        t.join(timeout=5)

    actual_duration = time.time() - t0
    with proc_lock:
        final_tel = proc_telemetry(proc_holder["proc"])
        _, final_lstat, _ = req(port, "GET", "/v1/learning/status", "reader")
        _, final_astat, _ = req(port, "GET", "/v1/artifacts/status", "reader")
        stop_serve(proc_holder["proc"])

    all_lats.sort()
    first_s = samples[0] if samples else {"rss_bytes": final_tel["rss_bytes"], "handles": final_tel["handles"]}
    peak_rss = max([s["rss_bytes"] for s in samples] + [final_tel["peak_rss_bytes"]])
    peak_handles = max([s["handles"] for s in samples] + [final_tel["handles"]])
    total_ops = sum(counters[k] for k in ("cascade_choice", "dynamic_choice", "dynamic_noul", "dynamic_score", "observe"))

    soak_report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(binary.relative_to(ROOT)) if binary.is_relative_to(ROOT) else str(binary),
        "binary_sha256": sha256_file(binary),
        "stage_executed": f"{args.duration_secs}s_learning_soak",
        "unexecuted_long_stages": ["1h", "6h", "24h"],
        "actual_duration_s": round(actual_duration, 2),
        "workers": args.workers,
        "restarts": proc_holder["restarts"],
        "counters": counters,
        "throughput_ops_per_s": round(total_ops / max(actual_duration, 0.1), 2),
        "latency_ms": {
            "p50": pct(all_lats, 0.50),
            "p95": pct(all_lats, 0.95),
            "p99": pct(all_lats, 0.99),
            "max": pct(all_lats, 1.0),
        },
        "rss": {
            "first_bytes": first_s["rss_bytes"],
            "last_bytes": final_tel["rss_bytes"],
            "peak_bytes": peak_rss,
        },
        "handles": {
            "first": first_s["handles"],
            "last": final_tel["handles"],
            "peak": peak_handles,
        },
        "final_storage_bytes": dir_bytes(data_dir),
        "final_learning_status": final_lstat,
        "final_artifact_status": final_astat,
        "lifecycle_events": lifecycle_events,
        "timeseries": samples,
    }
    Path(args.out_soak).write_text(json.dumps(soak_report, indent=2), encoding="utf-8")

    sustained = {
        "schema": 1,
        "generated_at": soak_report["generated_at"],
        "executed_stage": soak_report["stage_executed"],
        "actual_duration_s": soak_report["actual_duration_s"],
        "long_soak_stages": {
            "10m_baseline_learning_soak": "executed",
            "1h_staged": "not_executed",
            "6h_endurance": "not_executed",
            "24h_endurance": "not_executed",
        },
        "rss_first_bytes": soak_report["rss"]["first_bytes"],
        "rss_last_bytes": soak_report["rss"]["last_bytes"],
        "rss_peak_bytes": soak_report["rss"]["peak_bytes"],
        "handles_first": soak_report["handles"]["first"],
        "handles_last": soak_report["handles"]["last"],
        "handles_peak": soak_report["handles"]["peak"],
        "latency_ms": soak_report["latency_ms"],
        "total_operations": total_ops,
        "unexpected_errors": counters["unexpected_errors"],
        "action_authorized_violations": counters["action_authorized_violations"],
        "passed": (
            counters["unexpected_errors"] == 0
            and counters["action_authorized_violations"] == 0
            and proc_holder["restarts"] >= 1
            and counters["compile_ok"] >= 1
            and counters["promote_ok"] >= 1
        ),
    }
    Path(args.out_perf).write_text(json.dumps(sustained, indent=2), encoding="utf-8")
    print(json.dumps({
        "duration_s": soak_report["actual_duration_s"],
        "total_ops": total_ops,
        "rps": soak_report["throughput_ops_per_s"],
        "errors": counters["unexpected_errors"],
        "compile_ok": counters["compile_ok"],
        "promote_ok": counters["promote_ok"],
        "rss_peak_mib": round(peak_rss / (1024 * 1024), 2),
        "p99_ms": soak_report["latency_ms"]["p99"],
    }, indent=2))
    return 0 if sustained["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
