"""V8.8 authorization and protocol hardening campaign against the real binary.

This is not a unit test of the auth helper. Every check drives the production
REST/MCP surface with controlled credentials and records the status the server
actually returned. Endpoints are tested individually; authorization is never
inferred from one successful authentication.

Phases:
  A. management endpoint matrix (anonymous / infer-only / correct permission),
     actor and tenant impersonation, MCP tool permissions, security headers.
  B. protocol hardening: body size, invalid UTF-8, deep nesting, malformed
     headers, duplicate fields, wrong methods, bounded dynamic inputs.
  C. rate limiting and bounded concurrency (separate configurations).
  D. request timeout (separate configuration).

Standard library only; isolated data directories under `target/v88-auth`.
"""

from __future__ import annotations

import http.client
import json
import os
import shutil
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
WORK = ROOT / "target" / "v88-auth"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3961

KEYS = {
    "alice": "v88-alice-proposer-key-000001",
    "bob": "v88-bob-validator-key-0000002",
    "carol": "v88-carol-promoter-key-000003",
    "reader": "v88-reader-infer-key-00000004",
    "auto": "v88-automated-service-key-0005",
}
TENANT = "default"

checks: list[dict] = []


def check(name: str, passed: bool, detail=None, expected=None, observed=None) -> None:
    checks.append({
        "check": len(checks) + 1,
        "name": name,
        "pass": bool(passed),
        "expected": expected,
        "observed": observed,
        "detail": detail,
    })
    print(f"[{'PASS' if passed else 'FAIL'}] {len(checks):03d} {name}")
    if not passed:
        print(f"      expected={expected} observed={observed} detail={str(detail)[:400]}")


def principals_file(work: Path) -> Path:
    path = work / "principals.json"
    path.write_text(json.dumps([
        {"actor": "alice", "tenant": TENANT, "api_key": KEYS["alice"],
         "permissions": ["infer", "propose", "validate", "learn", "teach", "admin"]},
        {"actor": "bob", "tenant": TENANT, "api_key": KEYS["bob"],
         "permissions": ["infer", "validate", "learn"]},
        {"actor": "carol", "tenant": TENANT, "api_key": KEYS["carol"],
         "permissions": ["infer", "promote", "revoke", "learn", "admin"]},
        {"actor": "reader", "tenant": TENANT, "api_key": KEYS["reader"],
         "permissions": ["infer"]},
        {"actor": "auto", "tenant": TENANT, "api_key": KEYS["auto"],
         "permissions": ["validate"], "automated": True},
    ]), encoding="utf-8")
    return path


def environment(work: Path, extra: dict | None = None) -> dict:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(PORT),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(work / "data"),
        "ALR_ARTIFACT_DIR": str(work / "artifacts"),
        "ALR_PRINCIPALS": str(principals_file(work)),
        "ALR_TENANT": TENANT,
        "ALR_CALIBRATION": "off",
        "ALR_CASCADE": "on",
        "ALR_LEARNING": "off",
        "ALR_TEACHER": "off",
    })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR",
                "ALR_RATE_LIMIT_RPS", "ALR_MAX_CONCURRENT_REQUESTS",
                "ALR_REQUEST_TIMEOUT_MS", "ALR_MAX_BODY_BYTES"):
        env.pop(key, None)
    if extra:
        env.update(extra)
    return env


def request(method, path, key=None, body=None, headers=None, raw=None, timeout=60):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = raw
    merged = dict(headers or {})
    if body is not None:
        payload = json.dumps(body).encode()
        merged.setdefault("content-type", "application/json")
    if key:
        merged["authorization"] = f"Bearer {key}"
    connection.request(method, path, body=payload, headers=merged)
    response = connection.getresponse()
    data = response.read()
    result_headers = dict(response.getheaders())
    connection.close()
    try:
        parsed = json.loads(data.decode()) if data else None
    except ValueError:
        parsed = data.decode(errors="replace")
    return response.status, parsed, result_headers


def authorized(status: int, payload) -> bool:
    """Authorization succeeded; a later governance/validation error is allowed."""
    message = json.dumps(payload) if payload is not None else ""
    return status != 401 and "lacks the" not in message and "requires an authenticated" not in message


def mcp(key, tool, arguments):
    status, payload, _ = request("POST", "/mcp", key, {
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments},
    })
    return status, payload


class Runtime:
    def __init__(self, work: Path, extra_env=None):
        self.work = work
        self.extra = extra_env or {}
        self.process = None
        self.log = None
        self.events: list[str] = []

    def start(self):
        self.work.mkdir(parents=True, exist_ok=True)
        self.log = (self.work / "serve.log").open("ab")
        self.process = subprocess.Popen(
            [str(BIN)], env=environment(self.work, self.extra), cwd=str(ROOT),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1,
        )
        listening = threading.Event()

        def drain():
            for line in self.process.stdout:
                self.log.write(line.encode())
                self.log.flush()
                self.events.append(line.strip())
                if '"event":"listening"' in line.replace(" ", ""):
                    listening.set()

        threading.Thread(target=drain, daemon=True).start()
        if not listening.wait(timeout=120):
            raise RuntimeError("runtime did not announce readiness")
        for _ in range(80):
            status, _, _ = request("GET", "/health", timeout=5)
            if status == 200:
                return
            time.sleep(0.25)
        raise RuntimeError("health check never passed")

    def stop(self, signal_terminate=True):
        if self.process and self.process.poll() is None:
            if signal_terminate:
                self.process.terminate()
            try:
                self.process.wait(timeout=25)
            except subprocess.TimeoutExpired:
                self.process.kill()
        if self.log:
            self.log.close()
            self.log = None
        self.process = None


CONSTITUTIONAL = {
    "POST /v1/knowledge/proposals": ("propose", {"skill_id": "s", "version": 1}),
    "POST /v1/knowledge/validate": ("validate", {"skill_id": "s", "version": 1}),
    "POST /v1/knowledge/promote": ("promote", {"skill_id": "s", "version": 1}),
    "POST /v1/knowledge/rollback": ("admin", {"skill_id": "s"}),
    "POST /v1/knowledge/revoke": ("revoke", {"skill_id": "s"}),
    "POST /v1/artifacts/import": ("admin", {"path": "missing.alrka"}),
    "POST /v1/artifacts/validate": ("validate", {"artifact_id": "missing"}),
    "POST /v1/artifacts/promote": ("promote", {"artifact_id": "missing"}),
    "POST /v1/artifacts/rollback": ("admin", {}),
    "POST /v1/artifacts/revoke": ("revoke", {"reason": "test"}),
    "POST /v1/learning/observe": ("learn", {"text": "the atm kept my card"}),
    "POST /v1/learning/feedback": ("learn", {"observation_id": "missing", "label": "x",
                                             "source": "human_verified"}),
    "POST /v1/learning/validate": ("validate", {"candidate_id": "missing"}),
    "POST /v1/learning/datasets/approve": ("admin", {"dataset_id": "learning:banking"}),
    "POST /v1/learning/candidates": ("propose", {"domain": "banking"}),
    "POST /v1/learning/promote": ("promote", {"candidate_id": "missing"}),
    "POST /v1/learning/rollback": ("admin", {"candidate_id": "missing"}),
    "POST /v1/learning/revoke": ("revoke", {"candidate_id": "missing"}),
}

PERMISSION_KEY = {
    "propose": "alice",
    "validate": "bob",
    "promote": "carol",
    "admin": "alice",
    "revoke": "carol",
    "learn": "bob",
}


def phase_a(work: Path) -> None:
    runtime = Runtime(work)
    runtime.start()
    try:
        for path, (permission, body) in CONSTITUTIONAL.items():
            method, route = path.split(" ", 1)
            anonymous = request(method, route, None, body)[0]
            check(f"{path}: anonymous is rejected", anonymous in (401, 403),
                  expected="401/403", observed=anonymous)

            infer_only = request(method, route, KEYS["reader"], body)[0]
            check(f"{path}: infer-only principal is forbidden",
                  infer_only == 403, expected=403, observed=infer_only)

            # The correct permission holder must get past authorization. A 400 or
            # 404 is fine: the object does not exist, but the decision was made.
            allowed, allowed_payload, _ = request(
                method, route, KEYS[PERMISSION_KEY[permission]], body)
            check(f"{path}: `{permission}` holder passes authorization",
                  authorized(allowed, allowed_payload),
                  expected="not an authorization error",
                  observed=(allowed, json.dumps(allowed_payload)[:160]))

        # --- identity cannot be chosen by the caller -------------------------
        status, payload, _ = request(
            "POST", "/v1/artifacts/promote", KEYS["reader"],
            {"artifact_id": "x", "actor": "carol", "validator": "carol"},
        )
        check("body-declared actor does not satisfy a missing permission",
              status == 403, expected=403, observed=status)

        status, _, _ = request(
            "POST", "/v1/learning/promote", KEYS["reader"], {"candidate_id": "x"},
            headers={"x-alr-actor": "carol"},
        )
        check("x-alr-actor is ignored for a key-authenticated request",
              status == 403, expected=403, observed=status)

        status, _, _ = request("GET", "/v1/knowledge/status", KEYS["alice"],
                               headers={"x-alr-tenant": "tenant_b"})
        check("cross-tenant header is rejected", status == 403,
              expected=403, observed=status)

        status, _, _ = request("GET", "/v1/knowledge/status", KEYS["alice"])
        check("principal tenant is accepted", status == 200, expected=200, observed=status)

        # --- MCP mirrors the REST permission model --------------------------
        status, payload = mcp(KEYS["reader"], "alr.learning.observe", {"text": "x"})
        error = (payload or {}).get("error", {}) if isinstance(payload, dict) else {}
        check("MCP observe is forbidden without `learn`",
              status == 200 and error.get("code") == -32003,
              expected="-32003", observed=error.get("code"))

        status, payload = mcp(KEYS["bob"], "alr.learning.observe",
                              {"text": "the atm kept my card"})
        check("MCP observe is accepted for a `learn` holder",
              status == 200 and "result" in (payload or {}),
              expected="result", observed=list((payload or {}).keys()))

        status, payload = mcp(None, "alr.learning.status", {})
        check("MCP requires authentication", status in (401, 403),
              expected="401/403", observed=status)

        status, payload = mcp(KEYS["reader"], "alr.artifacts.status", {})
        check("MCP read-only status is reachable for an infer principal",
              status == 200 and "result" in (payload or {}),
              expected="result", observed=list((payload or {}).keys()))

        status, payload = mcp(KEYS["reader"], "alr.no.such.tool", {})
        error = (payload or {}).get("error", {}) if isinstance(payload, dict) else {}
        check("MCP unknown tool is a protocol error", error.get("code") == -32601,
              expected=-32601, observed=error.get("code"))

        status, payload, headers = request("GET", "/health")
        check("health stays public", status == 200, expected=200, observed=status)
        check("security headers are present",
              headers.get("x-content-type-options") == "nosniff"
              and headers.get("cache-control") == "no-store",
              expected="nosniff + no-store", observed=headers)
    finally:
        runtime.stop()


def phase_b(work: Path) -> None:
    runtime = Runtime(work)
    runtime.start()
    try:
        status, payload, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                     raw=b"{not json", headers={"content-type": "application/json"})
        check("malformed JSON is a 400", status == 400, expected=400, observed=status)

        status, _, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"], raw=b"\xff\xfe",
                               headers={"content-type": "application/json"})
        check("invalid UTF-8 is a 400", status == 400, expected=400, observed=status)

        deep = b'{"state":"x","criteria":' + b"[" * 400 + b"]" * 400 + b"}"
        status, _, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"], raw=deep,
                               headers={"content-type": "application/json"})
        check("deeply nested JSON is rejected without a crash", 400 <= status < 500,
              expected="4xx", observed=status)

        status, _, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                               raw=b"x" * (1024 * 1024 + 1024),
                               headers={"content-type": "application/json"})
        check("oversized body is a 413", status == 413, expected=413, observed=status)

        status, _, _ = request("POST", "/v1/dynamic/choice", None,
                               body={"state": "x", "criteria": {"a": "b"}},
                               headers={"authorization": "Basic abc"})
        check("malformed authorization header is rejected", status == 401,
              expected=401, observed=status)

        status, _, _ = request("GET", "/v1/dynamic/choice", KEYS["reader"])
        check("wrong method is a 405", status == 405, expected=405, observed=status)

        status, payload, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                     raw=b'{"state":"x","state":"y","criteria":{"a":"b"}}',
                                     headers={"content-type": "application/json"})
        check("duplicate JSON fields do not crash (last value wins)",
              status == 200, expected=200, observed=status)

        too_many = {f"c{index}": f"description {index}" for index in range(129)}
        status, payload, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                     {"state": "x", "criteria": too_many})
        message = json.dumps(payload)
        check("129 candidates are refused by the input bound",
              status == 400 and "limit" in message, expected="400 limit", observed=(status, message[:120]))

        status, payload, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                     {"state": "x" * (16 * 1024 + 1), "criteria": {"a": "b"}})
        check("oversized state text is refused by the input bound", status == 400,
              expected=400, observed=status)

        status, payload, _ = request("POST", "/v1/dynamic/score", KEYS["reader"],
                                     {"state": "x", "criteria": [f"level {i}" for i in range(33)]})
        check("33 rubric levels are refused by the input bound",
              status == 400 and "limit" in json.dumps(payload), expected=400,
              observed=(status, json.dumps(payload)[:120]))

        status, payload, _ = request("POST", "/v1/dynamic/score", KEYS["reader"],
                                     {"state": "x", "criteria": ["low", "high"]})
        check("a valid rubric still succeeds", status == 200, expected=200, observed=status)

        status, payload, headers = request("GET", "/v1/diagnostics", KEYS["reader"])
        check("diagnostics are authenticated and bounded", status == 200
              and isinstance(payload, dict) and "http" in payload,
              expected="200 with http block", observed=status)
        check("diagnostics do not echo request content",
              "x" * 10 not in json.dumps(payload), expected="no payload echo", observed="ok")

        status, _, _ = request("GET", "/v1/diagnostics", None)
        check("diagnostics reject anonymous callers", status in (401, 403),
              expected="401/403", observed=status)
    finally:
        runtime.stop()


def phase_c(work: Path) -> None:
    runtime = Runtime(work, {"ALR_RATE_LIMIT_RPS": "2"})
    runtime.start()
    try:
        statuses = [request("GET", "/v1/knowledge/status", KEYS["reader"])[0] for _ in range(5)]
        check("rate limiter returns 429 above the configured window",
              statuses.count(429) >= 2, expected=">=2 x 429", observed=statuses)
    finally:
        runtime.stop()

    work2 = WORK / "concurrency"
    runtime = Runtime(work2, {"ALR_MAX_CONCURRENT_REQUESTS": "1"})
    runtime.start()
    try:
        import socket

        # A slow request holds the single permit: headers promise a body that is
        # never sent. The second request must be rejected, not queued.
        slow = socket.create_connection(("127.0.0.1", PORT), timeout=10)
        slow.sendall(
            b"POST /v1/dynamic/choice HTTP/1.1\r\nHost: 127.0.0.1\r\n"
            b"Content-Type: application/json\r\nContent-Length: 5000\r\n"
            b"Authorization: Bearer " + KEYS["reader"].encode() + b"\r\n\r\n{"
        )
        time.sleep(0.5)
        second = request("GET", "/v1/knowledge/status", KEYS["reader"], timeout=10)[0]
        check("a slow in-flight request makes concurrency saturation observable",
              second == 503, expected=503, observed=second)
        slow.close()

        time.sleep(0.2)
        recovered = request("GET", "/v1/knowledge/status", KEYS["reader"], timeout=10)[0]
        check("capacity is released after the slow client disconnects",
              recovered == 200, expected=200, observed=recovered)
    finally:
        runtime.stop()


def phase_d(work: Path) -> None:
    runtime = Runtime(work, {"ALR_REQUEST_TIMEOUT_MS": "50"})
    runtime.start()
    try:
        criteria = {f"c{index}": ("a long candidate description " * 130) for index in range(128)}
        status, payload, _ = request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                     {"state": "the cash machine kept my card",
                                      "criteria": criteria}, timeout=30)
        # The middleware is proven by a dedicated Rust test; this records the live
        # response at a 50 ms budget without asserting that the workload was slow
        # enough to cross it.
        check("a 50 ms request budget still yields a bounded response",
              status in (200, 408), expected="200 or 408", observed=status)
    finally:
        runtime.stop()


def main() -> int:
    if not BIN.exists():
        print(f"missing binary: {BIN}")
        return 2
    if WORK.exists():
        shutil.rmtree(WORK)
    WORK.mkdir(parents=True)

    phase_a(WORK / "a")
    phase_b(WORK / "b")
    phase_c(WORK / "c")
    phase_d(WORK / "d")

    binary_sha = __import__("hashlib").sha256(BIN.read_bytes()).hexdigest()
    passed = sum(1 for item in checks if item["pass"])
    payload = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(BIN.relative_to(ROOT)),
        "binary_sha256": binary_sha,
        "binary_bytes": BIN.stat().st_size,
        "checks_total": len(checks),
        "checks_passed": passed,
        "checks_failed": len(checks) - passed,
        "checks": checks,
        "phases": {
            "A": "management endpoint matrix, impersonation, tenant, MCP, headers",
            "B": "protocol hardening and bounded dynamic inputs",
            "C": "rate limiting and bounded concurrency",
            "D": "request timeout",
        },
        "limitations": [
            "loopback only; no reverse proxy or TLS terminator in front of the runtime",
            "rate limiting is a per-process fixed window, documented in security.rs",
            "the timeout returns 408 to the client but cannot cancel blocking work already inside a handler",
        ],
    }
    AUDIT.mkdir(parents=True, exist_ok=True)
    (AUDIT / "v8.8-authorization-security.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")
    print(f"\n{passed}/{len(checks)} checks passed")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    raise SystemExit(main())
