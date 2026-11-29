"""V8.8 generation consistency and revocation test.

Measures the documented guarantee rather than an implied one:

  * snapshot mode (default): a decision computed from generation G may still be
    returned while a revocation is in flight. The response names G.
  * strong mode (`consistency: "strong"`): the active identity and generation are
    re-read after scoring; if either changed, the decision is refused with 409
    instead of being published against a revoked generation.

The linearization point is the re-read. A revocation that lands after the re-read
but before the socket write can still race the response; the test measures the
window it can actually observe and does not claim an end-to-end guarantee.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import v8_8_recovery as recovery  # noqa: E402

BIN = recovery.BIN
BASE = ROOT / "target" / "v88-generation"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3969
recovery.PORT = PORT
recovery.BASE = BASE
TEXT = recovery.FAMILIAR
checks: list[dict] = []


def check(name, passed, expected=None, observed=None, detail=None):
    checks.append({"check": len(checks) + 1, "name": name, "pass": bool(passed),
                   "expected": expected, "observed": observed, "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(checks):03d} {name}")
    if not passed:
        print(f"      expected={expected} observed={observed}")


def call(path, body):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=30)
    payload = json.dumps(body).encode()
    connection.request("POST", path, body=payload,
                       headers={"content-type": "application/json",
                                "authorization": f"Bearer {recovery.KEYS['reader']}"})
    response = connection.getresponse()
    raw = response.read()
    connection.close()
    return response.status, json.loads(raw) if raw else None


def admin(path, body):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
    payload = json.dumps(body).encode()
    connection.request("POST", path, body=payload,
                       headers={"content-type": "application/json",
                                "authorization": f"Bearer {recovery.KEYS['carol']}"})
    response = connection.getresponse()
    raw = response.read()
    connection.close()
    return response.status, json.loads(raw) if raw else None


def main() -> int:
    if not BIN.exists():
        print("missing binary")
        return 2
    if BASE.exists():
        shutil.rmtree(BASE)
    BASE.mkdir(parents=True)
    work = BASE / "base"
    work.mkdir(parents=True)
    expected = recovery.build_generation(work)

    runtime = recovery.Runtime(work)
    runtime.start()
    try:
        status, baseline = call("/v1/artifacts/decide", {"text": TEXT, "consistency": "strong"})
        original_generation = baseline.get("generation")
        check("strong mode returns the generation it was computed against",
              status == 200 and baseline.get("consistency") == "strong"
              and isinstance(original_generation, int),
              expected="200 with generation", observed=(status, baseline.get("consistency"),
                                                         original_generation))

        # Cost of the re-validation, measured on the same server.
        snapshot_times = []
        strong_times = []
        for _ in range(300):
            started = time.perf_counter()
            call("/v1/artifacts/decide", {"text": TEXT})
            snapshot_times.append((time.perf_counter() - started) * 1_000_000)
            started = time.perf_counter()
            call("/v1/artifacts/decide", {"text": TEXT, "consistency": "strong"})
            strong_times.append((time.perf_counter() - started) * 1_000_000)

        def median(values):
            ordered = sorted(values)
            return ordered[len(ordered) // 2]

        snapshot_p50 = median(snapshot_times)
        strong_p50 = median(strong_times)
        check("strong mode adds a bounded check, not a recomputation",
              strong_p50 < snapshot_p50 * 3 + 500,
              expected="<3x snapshot + 0.5ms",
              observed={"snapshot_p50_us": round(snapshot_p50, 1),
                        "strong_p50_us": round(strong_p50, 1)})

        stale_after_revoke = 0
        conflicts = 0
        measured = 0
        revoke_done = threading.Event()
        stop = threading.Event()

        def hammer():
            nonlocal stale_after_revoke, conflicts, measured
            while not stop.is_set():
                try:
                    status, body = call("/v1/artifacts/decide",
                                        {"text": TEXT, "consistency": "strong"})
                except OSError:
                    continue
                measured += 1
                if revoke_done.is_set() and status == 200:
                    stale_after_revoke += 1
                if status == 409:
                    conflicts += 1

        threads = [threading.Thread(target=hammer, daemon=True) for _ in range(8)]
        for thread in threads:
            thread.start()
        time.sleep(0.4)
        status, revoked = admin("/v1/learning/revoke", {"reason": "generation consistency"})
        revoke_done.set()
        time.sleep(0.4)
        stop.set()
        for thread in threads:
            thread.join(5)

        artifact_block = (revoked or {}).get("artifact") or {}
        check("revocation succeeds",
              status == 200 and artifact_block.get("cache_invalidated") is True,
              expected="200 cache_invalidated", observed=(status, revoked))
        check("no strong-mode decision computed from the revoked generation is published after revocation",
              stale_after_revoke == 0,
              expected=0, observed={"stale": stale_after_revoke, "measured": measured})
        check("the concurrent revocation test actually exercised the path",
              measured >= 100, expected=">=100 decisions",
              observed={"409": conflicts, "measured": measured})

        status, after = call("/v1/artifacts/decide", {"text": TEXT, "consistency": "strong"})
        check("after revocation strong mode refuses with 404 (no active generation)",
              status == 404, expected=404, observed=status)

        status, cascade_before = call("/v1/cascade/decide", {"text": TEXT})
        check("cascade no longer answers from the revoked generation",
              status == 200 and cascade_before.get("accepted") is False,
              expected="accepted false", observed=cascade_before.get("tier"))

        status, artifacts = admin("/v1/artifacts/status", {})
        # GET is not exposed through admin(); read status through the recovery helper.
        status, artifacts = recovery.request("GET", "/v1/artifacts/status", recovery.KEYS["reader"])
        check("revocation is durable in the registry",
              artifacts.get("active") is None
              and artifacts.get("generation", 0) > original_generation,
              expected="active null, generation advanced",
              observed={"active": artifacts.get("active"),
                        "generation": artifacts.get("generation")})

        # Restart must preserve the revoked state.
        runtime.stop()
        runtime.start()
        status, restarted = recovery.request("GET", "/v1/artifacts/status", recovery.KEYS["reader"])
        check("restart preserves the revocation and generation",
              restarted.get("active") is None
              and restarted.get("generation") == artifacts.get("generation"),
              expected="same revoked generation",
              observed={"active": restarted.get("active"),
                        "generation": restarted.get("generation")})
    finally:
        runtime.stop()

    passed = sum(1 for item in checks if item["pass"])
    payload = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(BIN.relative_to(ROOT)),
        "binary_sha256": hashlib.sha256(BIN.read_bytes()).hexdigest(),
        "checks_total": len(checks),
        "checks_passed": passed,
        "checks": checks,
        "linearization": {
            "strong_mode": "active identity and generation are re-read after scoring; mismatch returns 409",
            "window": "a revocation after the re-read and before the socket write can still race the response",
            "measured_stale_after_revocation": stale_after_revoke,
            "requests_measured": measured,
        },
        "cost_us": {"snapshot_p50": round(snapshot_p50, 1),
                    "strong_p50": round(strong_p50, 1),
                    "method": "300 sequential loopback round trips, median"},
        "limitations": [
            "loopback only; the window is sub-millisecond on this host",
            "the test cannot prove absence of a race in every scheduling; it records the observed window",
            "ordinary snapshot mode intentionally permits an in-flight decision to finish",
        ],
    }
    (AUDIT / "v8.8-generation-consistency.json").write_text(json.dumps(payload, indent=2),
                                                            encoding="utf-8")
    print(f"\n{passed}/{len(checks)} checks passed")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    raise SystemExit(main())
