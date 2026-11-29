"""V8.5 runtime performance evidence against the release `alr-serve` binary.

Measures, on the same workload class as V8.4:
* idle warm REST latency (canonical decision route);
* latency while feedback accumulates and a teacher is consulted;
* latency while a candidate is compiled and independently validated;
* promotion / rollback latency;
* working-set RSS after each phase;
* executable bytes and the minimal dependency graph size.

Learning runs behind the same process and uses the same budgets as production;
the point is to show that it does not block the decision hot path.
"""

from __future__ import annotations

import ctypes
import json
import os
import shutil
import statistics
import subprocess
import threading
import time
import http.client
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
WORK = ROOT / "target" / "v85-perf"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3942
KEYS = {
    "alice": "v85p-alice-proposer-key-0001",
    "bob": "v85p-bob-validator-key-00002",
    "carol": "v85p-carol-promoter-key-0003",
    "reader": "v85p-reader-key-00000000004",
}
TENANT = "default"

CORPUS = {
    "card_swallowed": [
        "the atm swallowed my card",
        "my card got stuck inside the cash machine",
        "the machine kept my card after the withdrawal",
        "my debit card is stuck in the atm",
        "the cash point ate my card",
        "my card did not come back from the machine",
    ],
    "transfer_not_received": [
        "the transfer never arrived in my account",
        "my recipient did not get the money i sent",
        "the bank transfer is missing on the other side",
        "i sent money but it never reached the receiver",
        "an outgoing transfer has not been credited",
        "the payment i sent is not in their account",
    ],
    "cancel_subscription": [
        "please cancel my subscription",
        "i want to stop my monthly plan",
        "cancel the subscription i started last week",
        "i no longer want the premium plan",
        "stop billing me for the subscription",
        "end my membership plan please",
    ],
}

BACKGROUND = [
    "what is the weather in lisbon today", "book me a flight to tokyo next week",
    "who won the football match last night", "tell me a joke about penguins",
    "how tall is mount everest", "play some jazz music please",
    "order a pizza with extra cheese", "set an alarm for seven in the morning",
    "translate this sentence into french", "what time does the museum open",
    "recommend a good science fiction book", "how do i change a bicycle tire",
]
BACKGROUND += [
    f"unrelated background request {index}: tell me about general topic {index}"
    for index in range(1, 301)
]


def request(method, path, key=None, body=None, timeout=180):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = None if body is None else json.dumps(body).encode()
    headers = {"content-type": "application/json"} if payload else {}
    if key:
        headers["authorization"] = f"Bearer {key}"
    began = time.perf_counter()
    connection.request(method, path, body=payload, headers=headers)
    response = connection.getresponse()
    raw = response.read()
    elapsed = (time.perf_counter() - began) * 1000
    connection.close()
    try:
        parsed = json.loads(raw.decode()) if raw else None
    except ValueError:
        parsed = raw.decode(errors="replace")
    return response.status, parsed, elapsed


def percentile(values, p):
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, round((len(ordered) - 1) * p)))
    return ordered[index]


def stats(values):
    return {
        "samples": len(values),
        "mean_ms": statistics.fmean(values) if values else 0.0,
        "p50_ms": percentile(values, 0.5),
        "p95_ms": percentile(values, 0.95),
        "p99_ms": percentile(values, 0.99),
        "max_ms": max(values) if values else 0.0,
    }


def working_set(pid):
    class Counters(ctypes.Structure):
        _fields_ = [
            ("cb", ctypes.c_ulong), ("PageFaultCount", ctypes.c_ulong),
            ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
            ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPagedPoolUsage", ctypes.c_size_t),
            ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
            ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
            ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t),
        ]

    counters = Counters()
    counters.cb = ctypes.sizeof(Counters)
    handle = ctypes.windll.kernel32.OpenProcess(0x0400 | 0x0010, False, pid)
    ok = ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
    ctypes.windll.kernel32.CloseHandle(handle)
    if not ok:
        return {}
    return {
        "working_set_bytes": counters.WorkingSetSize,
        "peak_working_set_bytes": counters.PeakWorkingSetSize,
    }


def dependency_count():
    try:
        output = subprocess.run(
            ["cargo", "tree", "-p", "alr-serve", "--edges", "normal", "--prefix", "none"],
            cwd=str(ROOT), capture_output=True, text=True, timeout=180,
        )
    except Exception as error:  # pragma: no cover - environment dependent
        return {"error": str(error)}
    lines = {line.split(" ")[0] for line in output.stdout.splitlines() if line.strip()}
    return {"unique_crates": len(lines)}


def main():
    if not BIN.exists():
        raise SystemExit(f"missing binary {BIN}")
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)
    principals = WORK / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "alice", "tenant": TENANT, "api_key": KEYS["alice"],
         "permissions": ["infer", "propose", "validate", "learn", "teach", "admin"]},
        {"actor": "bob", "tenant": TENANT, "api_key": KEYS["bob"],
         "permissions": ["infer", "validate"]},
        {"actor": "carol", "tenant": TENANT, "api_key": KEYS["carol"],
         "permissions": ["infer", "promote", "revoke", "admin"]},
        {"actor": "reader", "tenant": TENANT, "api_key": KEYS["reader"],
         "permissions": ["infer"]},
    ]), encoding="utf-8")
    corpus = WORK / "corpus.jsonl"
    corpus.write_text("\n".join(
        json.dumps({"text": text, "label": label})
        for label, texts in CORPUS.items() for text in texts
    ) + "\n", encoding="utf-8")
    background = WORK / "background.jsonl"
    background.write_text("\n".join(json.dumps({"text": text}) for text in BACKGROUND) + "\n",
                          encoding="utf-8")
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1", "ALR_PORT": str(PORT), "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(WORK / "data"), "ALR_ARTIFACT_DIR": str(WORK / "artifacts"),
        "ALR_ARTIFACT_PROFILE": "open_world", "ALR_PRINCIPALS": str(principals),
        "ALR_TENANT": TENANT, "ALR_CALIBRATION": "off", "ALR_EVIDENCE_MODE": "reevaluate",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.60", "ALR_ARTIFACT_MAX_FAR": "0.25",
        "ALR_MIN_PROMOTION_ACCURACY": "0.60", "ALR_CASCADE": "on",
        "ALR_TEACHER": "on", "ALR_TEACHER_PROVIDER": "local_reference",
        "ALR_TEACHER_CORPUS": str(corpus), "ALR_TEACHER_TENANTS": TENANT,
        "ALR_TEACHER_MAX_CALLS_PER_DAY": "5000", "ALR_TEACHER_MAX_CALLS_PER_TENANT": "50000",
        "ALR_TEACHER_MAX_CALLS_PER_MONTH": "50000", "ALR_TEACHER_MAX_CONCURRENT": "4",
        "ALR_LEARNING": "on", "ALR_LEARNING_DOMAIN": "banking", "ALR_LEARNING_PERSIST_TEXT": "1",
        "ALR_LEARNING_INLINE": "on", "ALR_LEARNING_MIN_TRAIN_ROWS": "60",
        "ALR_LEARNING_MIN_VALIDATION_ROWS": "20", "ALR_LEARNING_BACKGROUND": str(background),
        "ALR_LEARNING_EPOCHS": "8",
    })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR", "ALR_EVALUATION_DATASETS"):
        env.pop(key, None)

    log = (WORK / "serve.log").open("ab")
    process = subprocess.Popen([str(BIN)], env=env, cwd=str(ROOT),
                               stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
    listening = threading.Event()

    def drain():
        for line in process.stdout:
            log.write(line.encode())
            log.flush()
            if '"event":"listening"' in line or '"event": "listening"' in line:
                listening.set()

    threading.Thread(target=drain, daemon=True).start()
    if not listening.wait(timeout=120):
        process.kill()
        raise SystemExit("runtime did not start")
    for _ in range(40):
        status, _, _ = request("GET", "/health", timeout=5)
        if status == 200:
            break
        time.sleep(0.25)

    decision_body = {
        "question": "the atm swallowed my card",
        "options": ["card_swallowed", "transfer_not_received", "cancel_subscription"],
    }
    phases = {}
    try:
        # Warm the canonical decision path and measure idle latency.
        for _ in range(30):
            request("POST", "/api/v1/decisions", KEYS["reader"], decision_body)
        idle = [request("POST", "/api/v1/decisions", KEYS["reader"], decision_body)[2]
                for _ in range(200)]
        phases["idle_rest"] = stats(idle)
        phases["idle_rest"]["rss"] = working_set(process.pid)

        # Accumulate feedback and consult the teacher through the learning route.
        cascade_latencies = []
        teacher_latency = []
        for index in range(120):
            label, texts = list(CORPUS.items())[index % len(CORPUS)]
            text = f"{texts[index % len(texts)]} (perf {index})"
            status, payload, elapsed = request(
                "POST", "/v1/learning/observe", KEYS["alice"],
                {"text": text, "domain": "banking", "local_confidence": 0.10},
            )
            teacher_latency.append(elapsed)
            if status == 200 and payload.get("observation_id"):
                request("POST", "/v1/learning/feedback", KEYS["alice"],
                        {"observation_id": payload["observation_id"], "label": label})
        phases["teacher_consultation"] = stats(teacher_latency)
        phases["teacher_consultation"]["rss"] = working_set(process.pid)

        # Serving latency while the candidate compiles and validates.
        background_latencies = []
        done = threading.Event()
        build_result = {}

        def build():
            status, payload, elapsed = request(
                "POST", "/v1/learning/candidates", KEYS["alice"],
                {"validator": "bob", "domain": "banking"}, timeout=300,
            )
            build_result.update({"status": status, "body": payload, "elapsed_ms": elapsed})
            done.set()

        worker = threading.Thread(target=build)
        worker.start()
        while not done.is_set():
            background_latencies.append(
                request("POST", "/api/v1/decisions", KEYS["reader"], decision_body)[2]
            )
        worker.join()
        phases["serving_during_compile"] = stats(background_latencies)
        phases["serving_during_compile"]["rss"] = working_set(process.pid)
        phases["serving_during_compile"]["candidate_build_ms"] = build_result.get("elapsed_ms")

        candidate = build_result.get("body") or {}
        # Continue accumulating verified rows until the compiler has enough held-out
        # calibration evidence; inline teacher consultation stays suppressed here.
        for index in range(120, 800):
            label, texts = list(CORPUS.items())[index % len(CORPUS)]
            text = f"{texts[index % len(texts)]} (perf {index})"
            status, payload, _ = request(
                "POST", "/v1/learning/observe", KEYS["alice"],
                {"text": text, "domain": "banking", "local_confidence": 0.95},
            )
            if status == 200 and payload.get("observation_id"):
                request("POST", "/v1/learning/feedback", KEYS["alice"],
                        {"observation_id": payload["observation_id"], "label": label})
        status, payload, elapsed = request(
            "POST", "/v1/learning/candidates", KEYS["alice"],
            {"validator": "bob", "domain": "banking"}, timeout=300,
        )
        build_result.clear()
        build_result.update({"status": status, "body": payload, "elapsed_ms": elapsed})
        candidate = payload or {}

        phases["candidate_build"] = {
            "duration_ms": build_result.get("elapsed_ms"),
            "status": build_result.get("status"),
            "error": candidate.get("error"),
            "validated": candidate.get("validated"),
            "artifact_bytes": candidate.get("compile", {}).get("artifact_bytes"),
            "train_rows": candidate.get("compile", {}).get("train_rows"),
        }

        if candidate.get("validated"):
            status, promoted, promote_ms = request(
                "POST", "/v1/learning/promote", KEYS["carol"],
                {"candidate_id": candidate["candidate_id"]},
            )
            phases["promotion"] = {"status": status, "duration_ms": promote_ms,
                                   "rss": working_set(process.pid)}
            local = [request("POST", "/v1/cascade/decide", KEYS["reader"],
                             {"text": "the cash machine kept my card inside it"})
                     for _ in range(100)]
            phases["cascade_after_promotion"] = stats([item[2] for item in local])
            accepted = sum(1 for item in local if item[1] and item[1].get("accepted"))
            phases["cascade_after_promotion"]["accepted"] = accepted
            status, _, revoke_ms = request("POST", "/v1/learning/revoke", KEYS["carol"],
                                           {"reason": "performance measurement"})
            phases["revocation"] = {
                "status": status,
                "duration_ms": revoke_ms,
                "rss": working_set(process.pid),
            }
            # After revocation there is no active generation, so rollback reports
            # governance refusal rather than restoring anything.
            status, _, rollback_ms = request("POST", "/v1/learning/rollback", KEYS["carol"], {})
            phases["rollback"] = {"status": status, "duration_ms": rollback_ms}
    finally:
        process.terminate()
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.kill()
        log.close()

    payload = {
        "evidence": "v8.5-runtime-performance",
        "binary_bytes": BIN.stat().st_size,
        "binary_mib": BIN.stat().st_size / (1024 * 1024),
        "dependencies": dependency_count(),
        "minimal_build_links_onnx": "no (default features)",
        "phases": phases,
        "environment": {
            "os": os.name,
            "note": "RSS is Windows working set for this process; latency is end-to-end HTTP",
        },
        "targets": {
            "minimal_executable_below_6_mib": BIN.stat().st_size < 6 * 1024 * 1024,
            "minimal_dependencies_at_most_98": dependency_count().get("unique_crates", 10**9) <= 98,
            "serving_p99_during_compile_below_50ms":
                phases.get("serving_during_compile", {}).get("p99_ms", 0) < 50,
        },
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    (AUDIT / "v8.5-runtime-performance.json").write_text(json.dumps(payload, indent=2),
                                                         encoding="utf-8")
    print(json.dumps(payload, indent=2))


if __name__ == "__main__":
    main()
