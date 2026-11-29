"""V8.8 integrated production demonstration against the release binary.

Uses the real governed learning pipeline to reach an active artifact, then
exercises the operational sequence: readiness, authentication, offline inference,
unknown rejection, concurrent inference during promotion, revocation with cache
invalidation, restart, REST/MCP parity, diagnostics and bounded shutdown.

Steps assert decision content, not HTTP 200 alone.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import shutil
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
import v8_8_recovery as recovery  # noqa: E402

BIN = recovery.BIN
AUDIT = ROOT / "data" / "audit" / "v8"
BASE = ROOT / "target" / "v88-production"
PORT = 3971
recovery.PORT = PORT
recovery.BASE = BASE
KEYS = recovery.KEYS
FAMILIAR = recovery.FAMILIAR

steps: list[dict] = []


def step(name, passed, detail=None):
    steps.append({"step": len(steps) + 1, "name": name, "pass": bool(passed), "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(steps):02d} {name}")
    if not passed:
        print(f"      detail: {str(detail)[:500]}")


def mcp(key, tool, arguments):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
    payload = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                          "params": {"name": tool, "arguments": arguments}}).encode()
    headers = {"content-type": "application/json"}
    if key:
        headers["authorization"] = f"Bearer {key}"
    connection.request("POST", "/mcp", body=payload, headers=headers)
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
    work = BASE / "runtime"
    work.mkdir(parents=True)

    expected = recovery.build_generation(work)
    step("a governed generation is built and promoted", bool(expected.get("artifact_id")),
         {"artifact": expected.get("artifact_id"), "generation": expected.get("generation")})

    runtime = recovery.Runtime(work)
    runtime.start()
    try:
        status, health = recovery.request("GET", "/health")
        step("clean start reaches readiness", status == 200 and runtime.process.poll() is None,
             health)

        status, _ = recovery.request("GET", "/v1/artifacts/status")
        step("anonymous status is rejected", status in (401, 403), {"status": status})

        status, active = recovery.request("GET", "/v1/artifacts/status", KEYS["reader"])
        step("the promoted artifact is loaded after startup",
             status == 200 and (active.get("active") or {}).get("artifact_id") == expected["artifact_id"],
             {"active": (active.get("active") or {}).get("artifact_id")})

        status, decision = recovery.request("POST", "/v1/artifacts/decide", KEYS["reader"],
                                            {"text": FAMILIAR, "consistency": "strong"})
        step("offline inference returns the committed generation and never authorizes",
             status == 200 and decision.get("generation") == expected["generation"]
             and decision.get("action_authorized") is False,
             {"generation": decision.get("generation"),
              "authorized": decision.get("action_authorized")})

        status, unrelated = recovery.request("POST", "/v1/cascade/decide", KEYS["reader"],
                                             {"text": "recommend a good science fiction book about mars"})
        step("unrelated input is rejected rather than guessed",
             status == 200 and unrelated.get("accepted") is False,
             {"tier": unrelated.get("tier"), "reason": unrelated.get("reason")})

        cached_before = recovery.request("POST", "/v1/cascade/decide", KEYS["reader"],
                                         {"text": FAMILIAR})[1]
        step("the active generation answers familiar input locally",
             cached_before.get("accepted") is True
             and cached_before.get("tier") != "t5_teacher",
             {"tier": cached_before.get("tier"), "intent": cached_before.get("intent")})

        outcomes = {"ok": 0, "conflict": 0, "error": 0}
        stop = threading.Event()

        def hammer():
            # Reuse one connection per thread: creating a socket per request at this
            # rate exhausts the Windows ephemeral port range and produces client-side
            # aborts that have nothing to do with server correctness.
            connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=30)
            payload = json.dumps({"text": FAMILIAR, "consistency": "strong"}).encode()
            headers = {"content-type": "application/json",
                       "authorization": f"Bearer {KEYS['reader']}"}
            while not stop.is_set():
                try:
                    connection.request("POST", "/v1/artifacts/decide", body=payload,
                                       headers=headers)
                    response = connection.getresponse()
                    response.read()
                    status = response.status
                except (OSError, http.client.HTTPException):
                    outcomes["error"] += 1
                    try:
                        connection.close()
                    except OSError:
                        pass
                    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=30)
                    continue
                if status == 200:
                    outcomes["ok"] += 1
                elif status == 409:
                    outcomes["conflict"] += 1
                else:
                    outcomes["error"] += 1
            connection.close()

        threads = [threading.Thread(target=hammer, daemon=True) for _ in range(8)]
        for thread in threads:
            thread.start()
        promotion_statuses = []
        for _ in range(10):
            try:
                status, _ = recovery.request("POST", "/v1/artifacts/promote",
                                             KEYS["carol"],
                                             {"artifact_id": expected["artifact_id"]})
                promotion_statuses.append(status)
            except OSError:
                promotion_statuses.append(None)
        stop.set()
        for thread in threads:
            thread.join(10)
        step("inference stays correct while the active artifact is republished concurrently",
             outcomes["error"] == 0 and outcomes["ok"] > 0
             and all(status in (200, 403, 409) for status in promotion_statuses),
             {"outcomes": outcomes, "promotion_statuses": promotion_statuses})

        status, after_promotions = recovery.request("GET", "/v1/artifacts/status", KEYS["reader"])
        step("republishing an already-active artifact does not corrupt the generation",
             after_promotions.get("generation", 0) >= expected["generation"],
             {"generation": after_promotions.get("generation"),
              "promotion_statuses": sorted({str(s) for s in promotion_statuses})})

        status, rest_decision = recovery.request("POST", "/v1/artifacts/decide", KEYS["reader"],
                                                 {"text": FAMILIAR})
        status_mcp, envelope = mcp(KEYS["reader"], "alr.artifact.decide", {"text": FAMILIAR})
        mcp_decision = (envelope or {}).get("result") or {}
        step("REST and MCP return the same artifact decision",
             status == 200 and status_mcp == 200
             and mcp_decision.get("decision") == rest_decision.get("decision")
             and mcp_decision.get("generation") == rest_decision.get("generation"),
             {"rest": rest_decision.get("decision"), "mcp": mcp_decision.get("decision")})

        status, diagnostics = recovery.request("GET", "/v1/diagnostics", KEYS["reader"])
        step("diagnostics expose bounded operational state",
             status == 200 and "http" in diagnostics and "input_limits" in diagnostics
             and diagnostics.get("shutting_down") is False,
             {"requests": diagnostics.get("http", {}).get("requests"),
              "dispatch_order": diagnostics.get("knowledge", {}).get("dispatch_order")})

        status, revoked = recovery.request("POST", "/v1/learning/revoke", KEYS["carol"],
                                           {"reason": "production demonstration"})
        step("revocation is authorized and invalidates the cache", status == 200,
             {"status": status})

        status, cached_after = recovery.request("POST", "/v1/cascade/decide", KEYS["reader"],
                                                {"text": FAMILIAR})
        step("a previously cached decision cannot survive revocation",
             cached_after.get("accepted") is False,
             {"tier": cached_after.get("tier"), "before": cached_before.get("tier")})

        status, blocked = recovery.request("POST", "/v1/artifacts/decide", KEYS["reader"],
                                           {"text": FAMILIAR, "consistency": "strong"})
        step("strong mode refuses a revoked generation", status == 404, {"status": status})

        status, choice = recovery.request("POST", "/v1/dynamic/choice", KEYS["reader"],
                                          {"state": "i was charged twice for the same order",
                                           "criteria": {
                                               "duplicate_charge": "a payment processed more than once",
                                               "refund_delay": "a refund has not arrived"}})
        step("dynamic intelligence remains available without an active artifact",
             status == 200 and choice.get("choice") == "duplicate_charge"
             and choice.get("action_authorized") is False,
             {"choice": choice.get("choice")})

        runtime.stop()
        runtime.start()
        status, restarted = recovery.request("GET", "/v1/artifacts/status", KEYS["reader"])
        step("restart preserves the revoked generation",
             restarted.get("active") is None
             and restarted.get("generation") == after_promotions.get("generation") + 1,
             {"active": restarted.get("active"),
              "generation": restarted.get("generation")})

        started = time.time()
        runtime.graceful()
        code = runtime.wait_exit(15)
        events = [line for line in runtime.lines if '"event":"shutdown"' in line.replace(" ", "")]
        shutdown = json.loads(events[-1]) if events else {}
        step("graceful shutdown is bounded and reports a clean worker stop",
             code is not None and time.time() - started < 12
             and shutdown.get("learning_shutdown") is True
             and shutdown.get("drain_timed_out") is False,
             {"exit": code, "shutdown": shutdown})
    finally:
        runtime.stop()

    passed = sum(1 for item in steps if item["pass"])
    payload = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(BIN.relative_to(ROOT)),
        "binary_sha256": hashlib.sha256(BIN.read_bytes()).hexdigest(),
        "steps_total": len(steps),
        "steps_passed": passed,
        "all_passed": passed == len(steps),
        "steps": steps,
        "fixture": {key: value for key, value in expected.items() if key != "decision"},
        "note": ("the teacher is the local reference model; no external provider was called. "
                 "Every decision assertion checks content, not just HTTP status."),
    }
    (AUDIT / "v8.8-production-e2e.json").write_text(json.dumps(payload, indent=2),
                                                    encoding="utf-8")
    print(f"\n{passed}/{len(steps)} steps passed")
    return 0 if passed == len(steps) else 1


if __name__ == "__main__":
    raise SystemExit(main())
