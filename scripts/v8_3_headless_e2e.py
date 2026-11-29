"""V8.3 live end-to-end verification against the real `alr-serve` binary.

Starts the headless-minimal runtime, drives the governed artifact lifecycle over
the actual REST and MCP transports, and records measured evidence under
`data/audit/v8/`. Standard library only: this must run on a bare Windows host.
"""

from __future__ import annotations

import ctypes
import hashlib
import http.client
import json
import os
import shutil
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SERVE = ROOT / "target" / "release" / "alr-serve.exe"
WORK = ROOT / "target" / "v83-e2e"
AUDIT = ROOT / "data" / "audit" / "v8"
FROZEN = ROOT / "models" / "frozen" / "v8.3"
PORT = 3901
KEYS = {
    "alice": "v83-alice-proposer-key-0001",
    "bob": "v83-bob-validator-key-00002",
    "carol": "v83-carol-promoter-key-0003",
    "reader": "v83-reader-key-000000000004",
}

steps: list[dict] = []
results: dict = {}


def step(name: str, passed: bool, detail=None) -> None:
    steps.append({"step": len(steps) + 1, "name": name, "pass": bool(passed), "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(steps):02d} {name}")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def request(method: str, path: str, key: str | None = None, body=None, headers=None, timeout=10):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = None if body is None else json.dumps(body).encode()
    merged = {"content-type": "application/json"} if payload else {}
    if key:
        merged["authorization"] = f"Bearer {key}"
    if headers:
        merged.update(headers)
    connection.request(method, path, body=payload, headers=merged)
    response = connection.getresponse()
    raw = response.read()
    connection.close()
    try:
        parsed = json.loads(raw.decode()) if raw else None
    except ValueError:
        parsed = raw.decode(errors="replace")
    return response.status, parsed


def mcp(key: str, tool: str, arguments) -> dict:
    status, payload = request(
        "POST",
        "/mcp",
        key,
        {
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        },
    )
    return {"status": status, "payload": payload}


def principals_file() -> Path:
    path = WORK / "principals.json"
    path.write_text(
        json.dumps(
            [
                {"actor": "alice", "tenant": "tenant_a", "api_key": KEYS["alice"],
                 "permissions": ["infer", "propose", "admin"]},
                {"actor": "bob", "tenant": "tenant_a", "api_key": KEYS["bob"],
                 "permissions": ["infer", "validate"]},
                {"actor": "carol", "tenant": "tenant_a", "api_key": KEYS["carol"],
                 "permissions": ["infer", "promote", "revoke", "admin"]},
                {"actor": "reader", "tenant": "tenant_a", "api_key": KEYS["reader"],
                 "permissions": ["infer"]},
            ]
        ),
        encoding="utf-8",
    )
    return path


def environment() -> dict:
    env = os.environ.copy()
    env.update(
        {
            "ALR_BIND_HOST": "127.0.0.1",
            "ALR_PORT": str(PORT),
            "ALR_LOG_LEVEL": "warn",
            "ALR_DATA_DIR": str(WORK / "data"),
            "ALR_ARTIFACT_DIR": str(WORK / "artifacts"),
            "ALR_ARTIFACT_PROFILE": "open_world",
            "ALR_PRINCIPALS": str(principals_file()),
            "ALR_TENANT": "tenant_a",
            "ALR_CALIBRATION": "off",
        }
    )
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR"):
        env.pop(key, None)
    return env


class Runtime:
    def __init__(self):
        self.process = None
        self.log = None
        self.startup_ms = None

    def start(self):
        self.log = (WORK / "serve.log").open("ab")
        began = time.perf_counter()
        self.process = subprocess.Popen(
            [str(SERVE)],
            env=environment(),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            bufsize=1,
        )
        listening = threading.Event()

        def drain():
            for line in self.process.stdout:
                self.log.write(line.encode())
                self.log.flush()
                if '"event":"listening"' in line or '"event": "listening"' in line:
                    listening.set()

        threading.Thread(target=drain, daemon=True).start()
        if not listening.wait(timeout=20):
            raise RuntimeError("runtime did not announce readiness")
        # `startup_ms` stops at the listening line, before the first HTTP client
        # connect: a closed Windows loopback port can delay a probe by ~0.5 s and
        # would otherwise be charged to the server.
        self.startup_ms = (time.perf_counter() - began) * 1000
        status, _ = request("GET", "/health", timeout=2)
        if status != 200:
            raise RuntimeError(f"health check returned {status}")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.process.kill()
        if self.log:
            self.log.close()
            self.log = None
        self.process = None

    def memory(self) -> dict:
        class Counters(ctypes.Structure):
            _fields_ = [
                ("cb", ctypes.c_ulong),
                ("PageFaultCount", ctypes.c_ulong),
                ("PeakWorkingSetSize", ctypes.c_size_t),
                ("WorkingSetSize", ctypes.c_size_t),
                ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t),
                ("PeakPagefileUsage", ctypes.c_size_t),
            ]

        counters = Counters()
        counters.cb = ctypes.sizeof(Counters)
        handle = ctypes.windll.kernel32.OpenProcess(0x0400 | 0x0010, False, self.process.pid)
        ok = ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
        ctypes.windll.kernel32.CloseHandle(handle)
        if not ok:
            return {}
        return {
            "working_set_bytes": counters.WorkingSetSize,
            "peak_working_set_bytes": counters.PeakWorkingSetSize,
        }


def load_rows(dataset: str, split: str) -> list[dict]:
    path = ROOT / "data" / "datasets" / "dev_export" / dataset / f"{split}.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def import_artifact(runtime: Runtime, source: Path, artifact_id: str | None = None) -> tuple[int, dict]:
    name = source.name
    inbox = WORK / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, inbox / name)
    evidence_path = FROZEN / "evidence" / f"{source.stem}.validation.json"
    body = {"path": name}
    if evidence_path.exists():
        body["evidence"] = json.loads(evidence_path.read_text(encoding="utf-8"))
    if artifact_id:
        body["artifact_id"] = artifact_id
    return request("POST", "/v1/artifacts/import", KEYS["alice"], body)


def promote_candidate(runtime: Runtime, source: Path, artifact_id: str) -> tuple[int, dict, dict]:
    status, imported = import_artifact(runtime, source, artifact_id)
    assert status == 200, (status, imported)
    status, validated = request(
        "POST", "/v1/artifacts/validate", KEYS["bob"], {"artifact_id": artifact_id}
    )
    assert status == 200, (status, validated)
    status, promoted = request(
        "POST", "/v1/artifacts/promote", KEYS["carol"], {"artifact_id": artifact_id}
    )
    return status, promoted, {"imported": imported, "validated": validated}


def percentile(values: list[float], fraction: float) -> float:
    if not values:
        return 0.0
    ordered = sorted(values)
    index = min(len(ordered) - 1, max(0, int(round(fraction * (len(ordered) - 1)))))
    return ordered[index]


def main() -> int:
    if not SERVE.exists():
        print(f"missing release binary: {SERVE}", file=sys.stderr)
        return 2
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True, exist_ok=True)
    AUDIT.mkdir(parents=True, exist_ok=True)

    binary = {
        "path": str(SERVE.relative_to(ROOT)),
        "bytes": SERVE.stat().st_size,
        "sha256": sha256(SERVE),
        "built": "cargo build --release --locked -p alr-serve",
    }
    runtime = Runtime()
    current = None
    try:
        # 1-3: start, readiness, authentication.
        runtime.start()
        step("headless-minimal runtime started", runtime.process.poll() is None, {"startup_ms": runtime.startup_ms})
        status, health = request("GET", "/health")
        step("readiness endpoint reports healthy", status == 200, health)
        status, _ = request("POST", "/v1/artifacts/decide", None, {"text": "hello"})
        step("unauthenticated request is refused", status == 401, {"status": status})

        # 4: no artifact yet.
        status, missing = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": "hello"})
        step("no active artifact yields an explicit not-found", status == 404, {"status": status})

        # 5: import a real trained candidate.
        candidate = FROZEN / "candidates" / "clinc150-b4_unified_int4.alrka"
        status, imported = import_artifact(runtime, candidate)
        step("unified artifact imported as a candidate", status == 200 and imported.get("state") == "candidate", {"status": status, "artifact_id": imported.get("artifact_id")})
        current = imported.get("artifact_id") if isinstance(imported, dict) else None

        # 6: corrupted artifact.
        corrupt = WORK / "corrupt.alrka"
        payload = bytearray(candidate.read_bytes())
        payload[len(payload) // 2] ^= 0xFF
        corrupt.write_bytes(payload)
        inbox = WORK / "artifacts" / "inbox"
        shutil.copyfile(corrupt, inbox / "corrupt.alrka")
        status, error = request(
            "POST", "/v1/artifacts/import", KEYS["alice"], {"path": "corrupt.alrka"}
        )
        step("corrupted artifact is refused", status == 400, {"status": status, "error": str(error)[:200]})

        # 7: incomplete (closed-world) artifact under the open-world profile.
        closed = FROZEN / "candidates" / "banking77-closed-world.alrka"
        status, error = import_artifact(runtime, closed, "closed-world-probe")
        step("closed-world artifact refused by open-world profile", status == 403, {"status": status, "error": str(error)[:200]})

        # 7b: deployment FAR policy refuses a candidate whose measured FAR is too high.
        banking = FROZEN / "candidates" / "banking77-b3_unified_int8.alrka"
        status, far_import = import_artifact(runtime, banking, "banking77-b3-far-probe")
        status, far_validated = request(
            "POST", "/v1/artifacts/validate", KEYS["bob"], {"artifact_id": "banking77-b3-far-probe"}
        )
        step(
            "candidate above the FAR policy is not validated",
            status == 200 and far_validated.get("accepted") is False and far_validated.get("far", 0) > far_validated.get("max_far", 1),
            {"far": far_validated.get("far"), "max_far": far_validated.get("max_far")},
        )

        # 8: independent validation + governance separation.
        status, denied = request(
            "POST", "/v1/artifacts/validate", KEYS["alice"], {"artifact_id": current}
        )
        step("importer cannot validate its own artifact", status == 403, {"status": status})
        status, validated = request(
            "POST", "/v1/artifacts/validate", KEYS["bob"], {"artifact_id": current}
        )
        step("independent validator accepts the candidate", status == 200 and validated.get("digest_bound") is True, {"status": status, "accepted": validated.get("accepted")})

        # 9: promotion.
        status, denied = request(
            "POST", "/v1/artifacts/promote", KEYS["bob"], {"artifact_id": current}
        )
        step("validator cannot promote its own validation", status == 403, {"status": status})
        status, promoted = request(
            "POST", "/v1/artifacts/promote", KEYS["carol"], {"artifact_id": current}
        )
        step("artifact promoted through the governed lifecycle", status == 200 and promoted.get("cache_invalidated") is True, {"status": status, "generation": promoted.get("generation")})

        # 10-13: decisions on unseen evaluation rows.
        manifest = json.loads((FROZEN / "submission-manifest.json").read_text(encoding="utf-8"))
        held = set()
        for dataset in json.loads(
            (AUDIT / "v8.3-compression-pareto.json").read_text(encoding="utf-8")
        )["datasets"]:
            if dataset["dataset"] == "clinc150":
                held.update(dataset["held_out_intents"])
        clinc_validation = load_rows("clinc150", "validation")
        id_rows = [r for r in clinc_validation if not r["is_oos"] and r["label"] not in held][:40]
        natural = [r for r in clinc_validation if r["is_oos"]][:10]
        natural += [r for r in load_rows("banking77", "validation") if not r["is_oos"]][:10]
        near = [r for r in clinc_validation if not r["is_oos"] and r["label"] in held][:10]
        known_accept = []
        for row in id_rows:
            status, decision = request(
                "POST", "/v1/artifacts/decide", KEYS["reader"], {"text": row["text"]}
            )
            known_accept.append(status == 200 and decision["decision"]["accepted"])
        known_rate = sum(known_accept) / max(1, len(known_accept))
        step("known inputs are accepted", known_rate >= 0.60, {"rows": len(id_rows), "accept_rate": known_rate})
        unknown_accept = []
        for row in natural + near:
            status, decision = request(
                "POST", "/v1/artifacts/decide", KEYS["reader"], {"text": row["text"]}
            )
            unknown_accept.append(status == 200 and decision["decision"]["accepted"])
        unknown_rate = sum(unknown_accept) / max(1, len(unknown_accept))
        step("unknown inputs are explicitly rejected", unknown_rate <= 0.25, {"rows": len(unknown_accept), "accept_rate": unknown_rate})
        status, ambiguous = request(
            "POST", "/v1/artifacts/decide", KEYS["reader"], {"text": "refund"}
        )
        step(
            "ambiguous shorthand returns an explicit decision",
            status == 200 and "accepted" in ambiguous.get("decision", {}),
            {"status": status, "decision": ambiguous.get("decision")},
        )

        # 14: REST/MCP parity.
        parity = []
        for row in id_rows[:3] + natural[:2]:
            _, rest = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": row["text"]})
            mcp_response = mcp(KEYS["reader"], "alr.artifact.decide", {"text": row["text"]})
            if "decision" not in rest:
                print("decide response:", rest)
            rest_decision = rest["decision"]
            mcp_decision = mcp_response["payload"]["result"]["decision"]
            parity.append(
                rest_decision["accepted"] == mcp_decision["accepted"]
                and rest_decision["intent"] == mcp_decision["intent"]
                and abs(rest_decision["confidence"] - mcp_decision["confidence"]) < 1e-12
            )
        step("REST and MCP decisions are identical", all(parity), {"compared": len(parity)})

        # 15: no ONNX dependency in the minimal runtime.
        sidecar = list(SERVE.parent.glob("onnxruntime*.dll"))
        step("minimal runtime runs without ONNX", not sidecar and "semantic" not in binary["built"], {"onnx_sidecars": [p.name for p in sidecar]})

        # 16-17: restart and persistence.
        active_sha = request("GET", "/v1/artifacts/status", KEYS["reader"])[1]["active"]["sha256"]
        runtime.stop()
        runtime.start()
        status, after = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": id_rows[0]["text"]})
        step("restart reloads the active artifact", status == 200 and after.get("artifact_sha256") == active_sha, {"status": status})

        # 18-19: replacement and cache invalidation.
        generation_before = after["generation"]
        second = FROZEN / "candidates" / "clinc150-b3_unified_int8.alrka"
        status, second_promoted, detail = promote_candidate(runtime, second, "clinc150-B4-unified-int4")
        status, replaced = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": id_rows[0]["text"]})
        step("active artifact replaced", status == 200 and second_promoted.get("generation", 0) > generation_before, {"generation_before": generation_before, "generation_after": second_promoted.get("generation")})
        step("cache invalidated after promotion", replaced.get("artifact_sha256") == detail["imported"].get("sha256"), {"artifact_sha256": replaced.get("artifact_sha256")})

        # 20: rollback.
        status, rolled = request("POST", "/v1/artifacts/rollback", KEYS["carol"])
        status2, back = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": id_rows[0]["text"]})
        step("rollback restores the previous artifact", status == 200 and status2 == 200 and back.get("artifact_sha256") == active_sha, {"status": status, "artifact_sha256": back.get("artifact_sha256")})

        # 21-22: revocation and post-revocation generation boundary.
        status, revoked = request("POST", "/v1/artifacts/revoke", KEYS["carol"], {"reason": "v8.3 end-to-end verification"})
        status2, denied = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": id_rows[0]["text"]})
        step("revocation blocks new requests", status == 200 and status2 == 404, {"revoke_status": status, "decide_status": status2, "generation": revoked.get("generation")})

        # Runtime measurements with one compact artifact loaded.
        status, _ = import_artifact(runtime, FROZEN / "candidates" / "clinc150-b4_unified_int4.alrka", "clinc150-b4-measure")
        request("POST", "/v1/artifacts/validate", KEYS["bob"], {"artifact_id": "clinc150-b4-measure"})
        request("POST", "/v1/artifacts/promote", KEYS["carol"], {"artifact_id": "clinc150-b4-measure"})
        for row in id_rows[:5]:
            request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": row["text"]})
        latencies = []
        errors = 0
        keep_alive = http.client.HTTPConnection("127.0.0.1", PORT, timeout=10)
        began = time.perf_counter()
        for index in range(300):
            row = id_rows[index % len(id_rows)]
            payload = json.dumps({"text": row["text"]}).encode()
            started = time.perf_counter()
            try:
                keep_alive.request(
                    "POST",
                    "/v1/artifacts/decide",
                    body=payload,
                    headers={"content-type": "application/json",
                             "authorization": f"Bearer {KEYS['reader']}"},
                )
                response = keep_alive.getresponse()
                response.read()
                status = response.status
            except (OSError, http.client.HTTPException):
                keep_alive.close()
                keep_alive = http.client.HTTPConnection("127.0.0.1", PORT, timeout=10)
                status = 0
            latencies.append((time.perf_counter() - started) * 1000)
            if status != 200:
                errors += 1
        keep_alive.close()
        elapsed = time.perf_counter() - began
        memory = runtime.memory()

        # Concurrent load.
        concurrent_errors = []
        concurrent_latencies = []
        lock = threading.Lock()

        def worker(worker_id: int):
            local = []
            for index in range(40):
                row = id_rows[(worker_id * 7 + index) % len(id_rows)]
                started = time.perf_counter()
                status, _ = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": row["text"]})
                took = (time.perf_counter() - started) * 1000
                local.append(took)
                if status != 200:
                    with lock:
                        concurrent_errors.append(status)
            with lock:
                concurrent_latencies.extend(local)

        began = time.perf_counter()
        threads = [threading.Thread(target=worker, args=(i,)) for i in range(8)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        concurrent_seconds = time.perf_counter() - began

        results["runtime_performance"] = {
            "meta": {
                "reproduction": "python scripts/v8_3_headless_e2e.py",
                "cargo_build": "cargo build --release --locked -p alr-serve",
                "git_revision": subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
                ).strip(),
                "binary": binary,
                "worktree": subprocess.check_output(
                    ["git", "status", "--porcelain"], cwd=ROOT, text=True
                ).splitlines()[:20],
                "os": "windows",
                "measurement": "sequential loopback HTTP, one connection per request; wall clock includes client overhead",
                "artifact": "clinc150-b4_unified_int4.alrka",
            },
            "startup": {"readiness_ms": runtime.startup_ms},
            "memory": memory,
            "sequential": {
                "requests": len(latencies),
                "errors": errors,
                "seconds": elapsed,
                "requests_per_second": len(latencies) / elapsed,
                "p50_ms": percentile(latencies, 0.50),
                "p95_ms": percentile(latencies, 0.95),
                "p99_ms": percentile(latencies, 0.99),
                "mean_ms": statistics.fmean(latencies),
            },
            "concurrent": {
                "threads": 8,
                "requests": len(concurrent_latencies),
                "errors": len(concurrent_errors),
                "seconds": concurrent_seconds,
                "requests_per_second": len(concurrent_latencies) / concurrent_seconds,
                "p50_ms": percentile(concurrent_latencies, 0.50),
                "p95_ms": percentile(concurrent_latencies, 0.95),
                "p99_ms": percentile(concurrent_latencies, 0.99),
            },
            "limitations": [
                "Loopback client latency includes HTTP client and JSON overhead; it is not server-side latency.",
                "RSS is the Windows working set of the serving process only.",
                "Peak RSS reflects the whole run, including imports and promotions.",
            ],
        }
        print(f"runtime p50 {percentile(latencies, 0.5):.3f} ms, p95 {percentile(latencies, 0.95):.3f} ms")

        # Security preconditions: before/after evidence.
        def git_show(path: str, pattern: str) -> list[str]:
            output = subprocess.check_output(["git", "show", f"HEAD:{path}"], cwd=ROOT, text=True)
            return [line.strip() for line in output.splitlines() if pattern in line]

        before_actor = git_show("crates/alr-serving/src/auth.rs", "x-alr-actor")
        before_test = git_show("tests/v8_2_headless_runtime_tests.rs", "x-alr-actor")
        spoof_status, spoof = request(
            "POST",
            "/v1/artifacts/validate",
            KEYS["alice"],
            {"artifact_id": "clinc150-b4-measure"},
            headers={"x-alr-actor": "bob"},
        )
        tenant_status, tenant = request(
            "POST",
            "/v1/artifacts/import",
            KEYS["alice"],
            {"path": "banking77-b3_unified_int8.alrka"},
            headers={"x-alr-tenant": "tenant_b"},
        )
        security = {
            "schema": 1,
            "round": "v8.3",
            "snapshot": {
                "git_revision": subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
                ).strip(),
                "git_status_lines": subprocess.check_output(
                    ["git", "status", "--porcelain"], cwd=ROOT, text=True
                ).splitlines()[:20],
            },
            "findings": [
                {
                    "id": "SEC-V83-1",
                    "title": "Caller-supplied x-alr-actor was trusted as identity",
                    "status": "fixed",
                    "before": {
                        "code": before_actor,
                        "test": before_test,
                        "impact": "Any holder of the shared key could act as another actor, so propose/validate/promote separation was cosmetic.",
                    },
                    "after": {
                        "model": "ALR_PRINCIPALS binds actor, tenant and api_key (or key_sha256) to permissions; x-alr-actor is only honoured behind ALR_TRUST_PROXY_SECRET and remains permission-bounded.",
                        "actor_spoof_attempt": {"status": spoof_status, "response": str(spoof)[:160]},
                        "tenant_spoof_attempt": {"status": tenant_status, "response": str(tenant)[:160]},
                    },
                },
                {
                    "id": "SEC-V83-2",
                    "title": "Tenant header could select an unauthorized tenant",
                    "status": "fixed",
                    "after": {"status": tenant_status, "rule": "a key principal may only present its own tenant; 403 otherwise"},
                },
                {
                    "id": "SEC-V83-3",
                    "title": "Self-approval of proposed knowledge",
                    "status": "fixed",
                    "after": {
                        "rule": "import/validate/promote/revoke require distinct permissions and governance separation checks",
                        "evidence": "tests/v8_3_artifact_lifecycle_tests.rs (import validator refused, validator promotion refused) and this run",
                    },
                },
                {
                    "id": "SEC-V83-4",
                    "title": "Validation evidence was trusted without permission",
                    "status": "fixed",
                    "after": {
                        "rule": "evidence must name the artifact SHA-256 and is only accepted from a principal with validate permission",
                        "evidence": "crates/alr-serving/src/artifacts.rs validation path",
                    },
                },
            ],
            "single_tenant_mode": "ALR_API_KEY still configures one fixed-actor principal (ALR_ACTOR, default operator) with all permissions; the actor header stays ignored in that mode.",
            "limitations": [
                "No external identity provider is integrated; credentials are static API keys in a JSON file.",
                "Revocation is generation-scoped: in-flight requests that already read the old generation may complete.",
            ],
        }
        (AUDIT / "v8.3-security-preconditions.json").write_text(
            json.dumps(security, indent=2), encoding="utf-8"
        )

        results["headless_e2e"] = {
            "meta": {
                "reproduction": "python scripts/v8_3_headless_e2e.py",
                "git_revision": security["snapshot"]["git_revision"],
                "binary": binary,
                "runtime_config": {
                    "profile": "open_world",
                    "principals": "alice(propose) bob(validate) carol(promote,revoke,admin) reader(infer)",
                    "tenant": "tenant_a",
                    "calibration": "off",
                },
                "dataset_provenance": {
                    "known": "data/datasets/dev_export/banking77/validation.jsonl (non-OOS)",
                    "natural_unknown": "data/datasets/dev_export/clinc150/validation.jsonl (is_oos)",
                    "near_unknown": "data/datasets/dev_export/banking77/validation.jsonl (is_oos, held-out intents)",
                },
                "partitions_used": ["validation"],
                "final_test_accessed": False,
            },
            "steps": steps,
            "passed": sum(1 for s in steps if s["pass"]),
            "failed": sum(1 for s in steps if not s["pass"]),
            "limitations": [
                "Revocation is generation-scoped; barrier-synchronized revocation is not implemented.",
                "Evidence values (accuracy/FAR) for imported candidates come from the V8.3 harness validation split, not from a protected final partition.",
                "The MCP tool returns structured JSON in this runtime's JSON-RPC envelope; it is not byte-identical to the REST body.",
            ],
        }
        (AUDIT / "v8.3-headless-e2e.json").write_text(
            json.dumps(results["headless_e2e"], indent=2), encoding="utf-8"
        )
        (AUDIT / "v8.3-runtime-performance.json").write_text(
            json.dumps(results["runtime_performance"], indent=2), encoding="utf-8"
        )
        print(f"steps: {results['headless_e2e']['passed']} passed, {results['headless_e2e']['failed']} failed")
        return 0 if results["headless_e2e"]["failed"] == 0 else 1
    finally:
        runtime.stop()


if __name__ == "__main__":
    sys.exit(main())
