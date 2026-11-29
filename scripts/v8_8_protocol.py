"""Protocol-hardening probes against the real release binary.

The authorization campaign already covers bodies, candidate counts and rubric
sizes. This campaign adds the cases that need raw sockets: invalid UTF-8, deep
JSON nesting, duplicate fields, unsupported media types, oversized auth headers,
half-open connections and idle connection floods.

Every probe asserts the service stays up afterwards; a malformed input that
returns 400 but destabilizes the runtime is still a failure.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import socket
import time
from pathlib import Path

import v8_8_recovery as recovery

PORT = 3975
ROOT = recovery.ROOT
WORK = ROOT / "target" / "v88-protocol" / "runtime"
READER = recovery.KEYS["reader"]

checks: list[dict] = []


def check(name, passed, expected=None, observed=None, detail=None):
    checks.append({"check": len(checks) + 1, "name": name, "pass": bool(passed),
                   "expected": expected, "observed": observed, "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(checks):03d} {name}")
    if not passed:
        print(f"      expected={expected} observed={observed} detail={str(detail)[:300]}")


def raw(response_bytes: bytes) -> tuple[int, str]:
    connection = socket.create_connection(("127.0.0.1", PORT), timeout=5)
    try:
        connection.sendall(response_bytes)
        time.sleep(0.2)
        data = connection.recv(65536)
    finally:
        connection.close()
    first = data.split(b"\r\n", 1)[0].decode("latin-1")
    parts = first.split()
    if len(parts) < 2:
        return 0, data.decode("latin-1", errors="replace")
    return int(parts[1]), data.decode("latin-1", errors="replace")


def post(body: bytes, headers: dict | None = None, key: str | None = READER):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=30)
    try:
        merged = {"content-type": "application/json"}
        if key:
            merged["authorization"] = f"Bearer {key}"
        merged.update(headers or {})
        try:
            connection.request("POST", "/v1/dynamic/choice", body=body, headers=merged)
            response = connection.getresponse()
            payload = response.read().decode("utf-8", errors="replace")
            return response.status, payload
        except (ConnectionAbortedError, ConnectionResetError, BrokenPipeError):
            # The server may reset while the client is still streaming an oversized
            # body. That is a bounded refusal, but it is reported as a reset rather
            # than disguised as a 413.
            return "reset", ""
    finally:
        connection.close()


def health() -> int | None:
    try:
        connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=5)
        connection.request("GET", "/health")
        response = connection.getresponse()
        response.read()
        return response.status
    except OSError:
        return None


def main() -> int:
    recovery.PORT = PORT
    # The protocol campaign must pin the minimal build so a later semantic build
    # in target/release cannot silently change what was measured.
    recovery.BIN = ROOT / "target" / "release" / ("alr-serve-minimal.exe" if recovery.os.name == "nt"
                                                   else "alr-serve-minimal")
    runtime = recovery.Runtime(WORK)
    runtime.start()
    try:
        status, body = post(json.dumps({"state": "card declined on my purchase",
                                        "criteria": {"billing": "the card cannot be used",
                                                     "other": "an unrelated request"}}).encode())
        check("a well-formed request is accepted", status == 200, 200, status, body[:160])

        just_over = b'{"text":"' + b"a" * (1024 * 1024) + b'"}'
        status, _ = post(just_over)
        check("a body just over 1 MiB is refused with 413", status == 413, 413, status)

        big = b'{"text":"' + b"a" * (2 * 1024 * 1024) + b'"}'
        status, _ = post(big)
        check("a 2 MiB body is refused while streaming", status in (413, "reset"),
              "413 or reset", status)

        deep = b'{"text":' + b"[" * 4000 + b"]" * 4000 + b"}"
        status, _ = post(deep)
        check("4000-deep JSON nesting is refused, not parsed", status in (400, 413), "400/413", status)

        status, body = post(b'{"text":"\xff\xfe invalid utf8"}')
        check("invalid UTF-8 is refused", status == 400, 400, status,
              body[:120])

        status, _ = post(b'{"text":')
        check("truncated JSON is refused", status == 400, 400, status)

        status, _ = post(b'{"text": "a", "text": "b"}')
        check("duplicate fields do not crash or bypass bounds", status in (200, 400), "200/400", status)

        status, _ = post(json.dumps({"text": "x"}).encode(), {"content-type": "text/plain"})
        check("an unsupported content type is refused", status in (400, 415), "400/415", status)

        for label, header in (("empty", ""), ("scheme only", "Bearer"),
                              ("wrong scheme", "Basic abc"), ("huge token", "Bearer " + "a" * 8192)):
            status, _ = post(b'{"text":"x"}', {"authorization": header} if header else {})
            check(f"malformed authorization header ({label}) is refused",
                  status in (400, 401, 431), "400/401/431", status)

        status, _ = raw(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n")
        check("HTTP/1.1 absolute-form-less request is served", status == 200, 200, status)

        status, _ = raw(b"GET /health HTTP/1.0\r\n\r\n")
        check("HTTP/1.0 is served or refused explicitly", status in (200, 400, 505), "200/400/505", status)

        sockets = []
        for _ in range(300):
            sockets.append(socket.create_connection(("127.0.0.1", PORT), timeout=5))
        time.sleep(1.0)
        alive = health()
        for item in sockets:
            item.close()
        check("300 idle connections do not stop the service", alive == 200, 200, alive,
              "connections opened and held without sending a request")

        slow = socket.create_connection(("127.0.0.1", PORT), timeout=5)
        slow.sendall(b"POST /v1/choice HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n"
                     b"Authorization: Bearer " + READER.encode() + b"\r\nContent-Length: 1000\r\n\r\n{\"text\":")
        time.sleep(2.0)
        slow.close()
        time.sleep(0.5)
        alive = health()
        check("a half-open slow request does not stop the service", alive == 200, 200, alive)

        status, _ = post(json.dumps({"state": "card declined on my purchase",
                                     "criteria": {"billing": "the card cannot be used",
                                                  "other": "an unrelated request"}}).encode())
        check("the service still answers correctly after every malformed probe",
              status == 200, 200, status)
    finally:
        runtime.stop()

    result = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(recovery.BIN),
        "binary_sha256": hashlib.sha256(recovery.BIN.read_bytes()).hexdigest(),
        "port": PORT,
        "checks_total": len(checks),
        "checks_passed": sum(1 for item in checks if item["pass"]),
        "checks": checks,
        "limitations": [
            "loopback HTTP/1.1 only; h2c and TLS are not exercised",
            "no dependency on a real teacher or semantic model",
            "queue depth is observed indirectly through the concurrency guard",
        ],
    }
    out = ROOT / "data" / "audit" / "v8" / "v8.8-protocol-hardening.json"
    out.write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(f"{result['checks_passed']}/{result['checks_total']} protocol checks")
    return 0 if result["checks_passed"] == result["checks_total"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
