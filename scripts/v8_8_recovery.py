"""V8.8 persistence, crash recovery, backup/restore and shutdown verification.

Builds one real promoted generation through the governed learning pipeline, then
injects controlled failures into copies of that state:

  * SIGTERM during serving: bounded shutdown.
  * SIGKILL during a promotion/rollback loop: restart must recover a valid registry.
  * corrupt artifact registry: startup must fail closed with a diagnostic.
  * corrupt learning state: startup must fail closed with a diagnostic.
  * missing active artifact blob: startup must fail closed.
  * backup/restore: integrity, generation and decision parity; a restored
    pre-revocation backup is shown to resurrect revoked knowledge, which is why
    the documented procedure replays revocations instead of claiming otherwise.

Every failure is injected into an isolated copy under `target/v88-recovery`;
the maintainer's data directory is never touched.
"""

from __future__ import annotations

import hashlib
import http.client
import json
import os
import shutil
import signal
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
BASE = ROOT / "target" / "v88-recovery"
AUDIT = ROOT / "data" / "audit" / "v8"
PORT = 3963
TENANT = "default"
KEYS = {
    "alice": "v88r-alice-proposer-key-00001",
    "bob": "v88r-bob-validator-key-000002",
    "carol": "v88r-carol-promoter-key-00003",
    "reader": "v88r-reader-infer-key-000004",
}

checks: list[dict] = []


def check(name, passed, detail=None, expected=None, observed=None):
    checks.append({"check": len(checks) + 1, "name": name, "pass": bool(passed),
                   "expected": expected, "observed": observed, "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(checks):03d} {name}")
    if not passed:
        print(f"      expected={expected} observed={observed} detail={str(detail)[:300]}")


def request(method, path, key=None, body=None, timeout=30):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = json.dumps(body).encode() if body is not None else None
    headers = {"content-type": "application/json"} if payload else {}
    if key:
        headers["authorization"] = f"Bearer {key}"
    connection.request(method, path, body=payload, headers=headers)
    response = connection.getresponse()
    raw = response.read()
    connection.close()
    try:
        parsed = json.loads(raw.decode()) if raw else None
    except ValueError:
        parsed = raw.decode(errors="replace")
    return response.status, parsed


CORPUS = {
    "card_swallowed": [
        "the atm swallowed my card", "my card got stuck inside the cash machine",
        "the machine kept my card after the withdrawal", "my debit card is stuck in the atm",
        "the cash point ate my card", "my card did not come back from the machine",
        "the atm retained my bank card", "i left my card in the atm and it was kept",
        "the cash machine swallowed my debit card", "my card is trapped inside the atm",
    ],
    "transfer_not_received": [
        "the transfer never arrived in my account", "my recipient did not get the money i sent",
        "the bank transfer is missing on the other side", "i sent money but it never reached the receiver",
        "an outgoing transfer has not been credited", "the payment i sent is not in their account",
        "my friend never received the transfer i made", "the wire transfer did not land",
        "money i transferred is still missing", "the transfer shows sent but not received",
    ],
    "cancel_subscription": [
        "please cancel my subscription", "i want to stop my monthly plan",
        "cancel the subscription i started last week", "i no longer want the premium plan",
        "stop billing me for the subscription", "end my membership plan please",
        "i need to cancel my recurring plan", "turn off my subscription renewal",
        "close my subscription account", "i want to quit the paid plan",
    ],
}
BACKGROUND = [f"unrelated background request {index}: tell me about general topic {index}"
              for index in range(1, 301)]
FAMILIAR = "the atm swallowed my card again"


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
    ]), encoding="utf-8")
    return path


def corpus_file(work: Path) -> Path:
    path = work / "teacher-corpus.jsonl"
    with path.open("w", encoding="utf-8") as handle:
        for label, texts in CORPUS.items():
            for text in texts:
                handle.write(json.dumps({"text": text, "label": label}) + "\n")
    return path


def background_file(work: Path) -> Path:
    path = work / "background.jsonl"
    with path.open("w", encoding="utf-8") as handle:
        for text in BACKGROUND:
            handle.write(json.dumps({"text": text}) + "\n")
    return path


def environment(work: Path) -> dict:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1", "ALR_PORT": str(PORT), "ALR_LOG_LEVEL": "info",
        "ALR_DATA_DIR": str(work / "data"),
        "ALR_ARTIFACT_DIR": str(work / "artifacts"),
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_PRINCIPALS": str(principals_file(work)),
        "ALR_TENANT": TENANT, "ALR_CALIBRATION": "off",
        "ALR_EVIDENCE_MODE": "reevaluate",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.60", "ALR_ARTIFACT_MAX_FAR": "0.25",
        "ALR_MIN_PROMOTION_ACCURACY": "0.60",
        "ALR_CASCADE": "on", "ALR_CASCADE_CONFIDENT_PROB": "0.45",
        "ALR_TEACHER": "on", "ALR_TEACHER_PROVIDER": "local_reference",
        "ALR_TEACHER_CORPUS": str(corpus_file(work)),
        "ALR_TEACHER_REVISION": "recovery-v8.8", "ALR_TEACHER_TENANTS": TENANT,
        "ALR_LEARNING": "on", "ALR_LEARNING_DOMAIN": "banking",
        "ALR_LEARNING_PERSIST_TEXT": "1", "ALR_LEARNING_INLINE": "on",
        "ALR_LEARNING_MIN_TRAIN_ROWS": "60", "ALR_LEARNING_MIN_VALIDATION_ROWS": "20",
        "ALR_LEARNING_BACKGROUND": str(background_file(work)),
        "ALR_LEARNING_EPOCHS": "8", "ALR_LEARNING_WORKER_MS": "150",
        "ALR_LEARNING_MAX_OBSERVATIONS": "5000",
        "ALR_SHUTDOWN_GRACE_MS": "3000",
    })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR", "ALR_EVALUATION_DATASETS"):
        env.pop(key, None)
    return env


class Runtime:
    def __init__(self, work: Path, expect_start=True):
        self.work = work
        self.expect_start = expect_start
        self.process = None
        self.lines: list[str] = []

    def start(self, timeout=120):
        self.work.mkdir(parents=True, exist_ok=True)
        log = open(self.work / "serve.log", "ab")
        self.process = subprocess.Popen(
            [str(BIN)], env=environment(self.work), cwd=str(ROOT),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1,
            creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0,
        )
        listening = threading.Event()

        def drain():
            for line in self.process.stdout:
                log.write(line.encode())
                log.flush()
                self.lines.append(line.strip())
                if '"event":"listening"' in line.replace(" ", ""):
                    listening.set()

        threading.Thread(target=drain, daemon=True).start()
        if not self.expect_start:
            return listening
        if not listening.wait(timeout=timeout):
            raise RuntimeError("runtime did not announce readiness")
        for _ in range(80):
            try:
                if request("GET", "/health", timeout=3)[0] == 200:
                    return
            except OSError:
                pass
            time.sleep(0.25)
        raise RuntimeError("health check never passed")

    def wait_exit(self, timeout=30):
        try:
            return self.process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            return None

    def kill(self):
        if self.process and self.process.poll() is None:
            if os.name == "nt":
                subprocess.run(["taskkill", "/F", "/PID", str(self.process.pid)],
                               capture_output=True)
            else:
                self.process.send_signal(signal.SIGKILL)
            self.wait_exit(10)

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            if self.wait_exit(20) is None:
                self.kill()

    def graceful(self):
        """Deliver a console interrupt so tokio::signal::ctrl_c observes it."""
        if self.process and self.process.poll() is None:
            if os.name == "nt":
                os.kill(self.process.pid, signal.CTRL_BREAK_EVENT)
            else:
                self.process.send_signal(signal.SIGTERM)


def observe(text, confidence=0.95):
    return request("POST", "/v1/learning/observe", KEYS["alice"],
                   {"text": text, "domain": "banking", "local_confidence": confidence})


def seed(rows=800) -> int:
    labels = list(CORPUS.items())
    submitted = 0
    for index in range(rows):
        label, texts = labels[index % len(labels)]
        text = f"{texts[(index // len(labels)) % len(texts)]} (case {index})"
        status, payload = observe(text)
        if status != 200 or not isinstance(payload, dict) or not payload.get("recorded"):
            continue
        status, result = request("POST", "/v1/learning/feedback", KEYS["alice"],
                                 {"observation_id": payload["observation_id"],
                                  "label": label, "source": "human_verified"})
        if status == 200 and result.get("state") == "quarantined":
            submitted += 1
    return submitted


def build_generation(work: Path) -> dict:
    runtime = Runtime(work)
    runtime.start()
    try:
        check("fixture runtime starts", True)
        submitted = seed()
        check("supervision accumulated", submitted >= 700, expected=">=700", observed=submitted)
        status, candidate = request("POST", "/v1/learning/candidates", KEYS["alice"],
                                    {"domain": "banking"}, timeout=180)
        candidate_id = (candidate or {}).get("candidate_id")
        check("candidate compiled", status == 200 and bool(candidate_id),
              expected="200", observed=(status, str(candidate)[:200]))
        request("POST", "/v1/learning/datasets/approve", KEYS["carol"],
                {"dataset_id": "learning:banking"})
        status, validated = request("POST", "/v1/learning/validate", KEYS["bob"],
                                    {"candidate_id": candidate_id}, timeout=180)
        check("candidate independently validated",
              status == 200 and validated.get("validated") is True,
              expected="validated", observed=(status, str(validated)[:200]))
        status, promoted = request("POST", "/v1/learning/promote", KEYS["carol"],
                                   {"candidate_id": candidate_id}, timeout=120)
        check("candidate promoted", status == 200 and promoted.get("state") == "active",
              expected="active", observed=(status, str(promoted)[:200]))
        status, artifacts = request("GET", "/v1/artifacts/status", KEYS["reader"])
        active = artifacts.get("active") or {}
        status, decision = request("POST", "/v1/artifacts/decide", KEYS["reader"],
                                   {"text": FAMILIAR})
        return {
            "candidate_id": candidate_id,
            "artifact_id": active.get("artifact_id"),
            "sha256": active.get("sha256"),
            "generation": artifacts.get("generation"),
            "decision": decision,
        }
    finally:
        runtime.stop()


def phase_graceful_shutdown(work: Path, expected: dict) -> None:
    runtime = Runtime(work)
    runtime.start()
    try:
        check("restart preserves the active generation",
              request("GET", "/v1/artifacts/status", KEYS["reader"])[1].get("active", {}).get("artifact_id")
              == expected["artifact_id"])
        started = time.time()
        runtime.graceful()
        code = runtime.wait_exit(15)
        elapsed = time.time() - started
        check("SIGTERM exits within the bounded drain window",
              code is not None and elapsed < 12, expected="<12s", observed=round(elapsed, 2))
        events = [line for line in runtime.lines if '"event":"shutdown"' in line.replace(" ", "")]
        shutdown = json.loads(events[-1]) if events else {}
        check("shutdown reports a clean learning worker stop",
              shutdown.get("learning_shutdown") is True
              and shutdown.get("drain_timed_out") is False,
              expected="learning_shutdown true", observed=shutdown)
        check("shutdown reports the configured grace window",
              shutdown.get("grace_ms") == 3000, expected=3000, observed=shutdown.get("grace_ms"))
    finally:
        runtime.stop()

    cycles = 5
    ok = True
    for _ in range(cycles):
        rt = Runtime(work)
        rt.start()
        ok = ok and request("GET", "/ready", KEYS["reader"])[0] == 200
        rt.stop()
    check("repeated start/stop cycles remain ready", ok, expected=f"{cycles}/{cycles}",
          observed="ok" if ok else "failure")


def phase_crash(work: Path, expected: dict) -> None:
    runtime = Runtime(work)
    runtime.start()
    try:
        generations = []
        for attempt in range(1, 6):
            stop = threading.Event()

            def loop():
                while not stop.is_set():
                    try:
                        request("POST", "/v1/artifacts/rollback", KEYS["carol"], {}, timeout=5)
                        request("POST", "/v1/artifacts/promote", KEYS["carol"],
                                {"artifact_id": expected["artifact_id"]}, timeout=5)
                    except OSError:
                        # Expected once the process is killed mid-request.
                        pass
                    time.sleep(0.01)

            thread = threading.Thread(target=loop, daemon=True)
            thread.start()
            time.sleep(0.15 + 0.07 * attempt)
            runtime.kill()
            stop.set()
            thread.join(5)
            runtime = Runtime(work)
            runtime.start()
            status, artifacts = request("GET", "/v1/artifacts/status", KEYS["reader"])
            generation = artifacts.get("generation")
            generations.append(generation)
            active = artifacts.get("active")
            records = {record["artifact_id"]: record for record in artifacts.get("records", [])}
            consistent = status == 200 and (
                active is None
                or (active.get("artifact_id") in records
                    and records[active["artifact_id"]]["state"] == "active")
            )
            check(f"crash {attempt}: registry parses and active state is consistent",
                  consistent, expected="consistent registry",
                  observed={"generation": generation, "active": active})
            if attempt == 5:
                check("generation did not move backwards across crashes",
                      all(generations[index] <= generations[index + 1]
                          for index in range(len(generations) - 1)),
                      expected="monotonic", observed=generations)
    finally:
        runtime.stop()


def expect_start_failure(work: Path, label: str, fragment: str) -> None:
    runtime = Runtime(work, expect_start=False)
    listening = runtime.start()
    code = runtime.wait_exit(45)
    text = "\n".join(runtime.lines)
    check(label, code not in (None, 0) and fragment.lower() in text.lower(),
          expected=f"non-zero exit mentioning `{fragment}`",
          observed={"exit": code, "listening": listening.is_set(),
                    "tail": text[-400:]})
    runtime.stop()


def phase_corruption(work: Path, expected: dict) -> None:
    # Make the precondition explicit: the crash phase may have left the artifact
    # rolled back, and a registry with no active artifact would start cleanly for
    # the wrong reason.
    runtime = Runtime(work)
    runtime.start()
    active_sha = expected["sha256"]
    try:
        status = request("GET", "/v1/artifacts/status", KEYS["reader"])[1] or {}
        if not status.get("active"):
            request("POST", "/v1/artifacts/promote", KEYS["carol"],
                    {"artifact_id": expected["artifact_id"]})
            status = request("GET", "/v1/artifacts/status", KEYS["reader"])[1] or {}
        active_sha = (status.get("active") or {}).get("sha256") or active_sha
    finally:
        runtime.stop()

    corrupt = BASE / "corrupt-registry"
    shutil.copytree(work, corrupt)
    registry = corrupt / "artifacts" / "registry.json"
    registry.write_bytes(registry.read_bytes()[: len(registry.read_bytes()) // 2])
    expect_start_failure(corrupt, "corrupt artifact registry fails closed",
                         "not valid JSON")

    corrupt_state = BASE / "corrupt-learning"
    shutil.copytree(work, corrupt_state)
    state = corrupt_state / "data" / "learning-root" / "learning" / TENANT / "state.json"
    if not state.exists():
        candidates = list((corrupt_state / "data").rglob("state.json"))
        state = candidates[0] if candidates else state
    state.write_bytes(state.read_bytes()[: len(state.read_bytes()) // 2])
    expect_start_failure(corrupt_state, "corrupt learning state fails closed",
                         "refusing to start with a reset store")

    missing = BASE / "missing-artifact"
    shutil.copytree(work, missing)
    active_blob = missing / "artifacts" / f"{active_sha}.alrka"
    removed = False
    if active_blob.exists():
        active_blob.unlink()
        removed = True
    expect_start_failure(missing, "missing active artifact blob fails closed",
                         "refusing to start without the committed generation")
    if not removed:
        checks[-1]["detail"] = (f"no blob named {active_blob.name}; "
                                 f"present={[p.name for p in (missing / 'artifacts').glob('*.alrka')]}")


def phase_backup(work: Path, expected: dict) -> None:
    runtime = Runtime(work)
    runtime.start()
    before_status, before = request("GET", "/v1/artifacts/status", KEYS["reader"])
    before_decision = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": FAMILIAR})[1]
    runtime.stop()

    backup = BASE / "backup"
    if backup.exists():
        shutil.rmtree(backup)
    shutil.copytree(work, backup)
    restored = BASE / "restored"
    if restored.exists():
        shutil.rmtree(restored)
    shutil.copytree(backup, restored)

    runtime = Runtime(restored)
    runtime.start()
    try:
        after_status, after = request("GET", "/v1/artifacts/status", KEYS["reader"])
        after_decision = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": FAMILIAR})[1]
        check("restored runtime answers the status endpoint",
              after_status == 200 and isinstance(after, dict),
              expected=200, observed=(after_status, str(after)[:200]))
        after = after or {}
        before = before or {}
        after_decision = after_decision or {}
        before_decision = before_decision or {}
        check("restored runtime keeps the same active artifact",
              (after.get("active") or {}).get("artifact_id")
              == (before.get("active") or {}).get("artifact_id"),
              expected=(before.get("active") or {}).get("artifact_id"),
              observed=(after.get("active") or {}).get("artifact_id"))
        check("restored runtime keeps the same generation",
              after.get("generation") == before.get("generation"),
              expected=before.get("generation"), observed=after.get("generation"))
        check("restored runtime answers identically",
              after_decision.get("decision") == before_decision.get("decision"),
              expected="identical decision", observed=after_decision.get("decision"))

        status, revoked = request("POST", "/v1/learning/revoke", KEYS["carol"],
                                  {"reason": "backup boundary check"})
        check("revocation succeeds before the second backup", status == 200,
              expected=200, observed=(status, str(revoked)[:200]))
    finally:
        runtime.stop()

    post_revoke = BASE / "post-revoke"
    if post_revoke.exists():
        shutil.rmtree(post_revoke)
    shutil.copytree(restored, post_revoke)

    runtime = Runtime(post_revoke)
    runtime.start()
    try:
        check("a post-revocation backup restores with nothing active",
              request("GET", "/v1/artifacts/status", KEYS["reader"])[1].get("active") is None,
              expected="active null", observed="see status")
        status, decision = request("POST", "/v1/artifacts/decide", KEYS["reader"],
                                   {"text": FAMILIAR})
        check("revoked knowledge cannot answer after restore",
              status == 404, expected=404, observed=status)
    finally:
        runtime.stop()

    # Negative finding, kept on purpose: restoring the pre-revocation snapshot
    # reactivates the artifact. This is why the procedure replays the revocation
    # ledger after a restore instead of calling a file copy sufficient.
    old = BASE / "restored-old-backup"
    if old.exists():
        shutil.rmtree(old)
    shutil.copytree(backup, old)
    runtime = Runtime(old)
    runtime.start()
    try:
        active = request("GET", "/v1/artifacts/status", KEYS["reader"])[1].get("active") or {}
        check("a pre-revocation backup does resurrect revoked knowledge (documented hazard)",
              active.get("artifact_id") == expected["artifact_id"],
              expected=expected["artifact_id"], observed=active.get("artifact_id"))
    finally:
        runtime.stop()


def main() -> int:
    if not BIN.exists():
        print(f"missing binary: {BIN}")
        return 2
    if BASE.exists():
        shutil.rmtree(BASE)
    BASE.mkdir(parents=True)
    work = BASE / "base"
    work.mkdir(parents=True)

    expected = build_generation(work)
    check("fixture has an active artifact", bool(expected.get("artifact_id")),
          expected="artifact", observed=expected.get("artifact_id"))

    # Everything below mutates state. Corruption and backup tests run against a
    # pristine snapshot taken immediately after the fixture was promoted, so they
    # do not depend on where the crash loop happened to leave the generation.
    pristine = BASE / "pristine"
    shutil.copytree(work, pristine)

    phase_graceful_shutdown(work, expected)
    phase_crash(work, expected)
    phase_corruption(pristine, expected)
    phase_backup(pristine, expected)

    passed = sum(1 for item in checks if item["pass"])
    payload = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "binary": str(BIN.relative_to(ROOT)),
        "binary_sha256": hashlib.sha256(BIN.read_bytes()).hexdigest(),
        "checks_total": len(checks),
        "checks_passed": passed,
        "checks_failed": len(checks) - passed,
        "checks": checks,
        "fixture": {key: value for key, value in expected.items() if key != "decision"},
        "protocol": {
            "kill": "SIGKILL (taskkill /F on Windows) during an artifact promotion/rollback loop",
            "shutdown_grace_ms": 3000,
            "corruption": "byte truncation of the registry, learning state and active blob",
            "backup": "copy of the data and artifact directories into an isolated runtime",
        },
        "limitations": [
            "Windows directory fsync is a no-op in std; rename durability relies on NTFS journaling",
            "no container termination and no disk-full injection (no Docker/WSL on this host)",
            "process-kill timing is coarse: the loop makes a partial write likely, not guaranteed",
        ],
    }
    (AUDIT / "v8.8-crash-recovery.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")
    backup_payload = {key: value for key, value in payload.items() if key != "checks"}
    backup_payload["checks"] = [item for item in checks if "backup" in item["name"].lower()
                                or "restore" in item["name"].lower()
                                or "revoked" in item["name"].lower()]
    (AUDIT / "v8.8-backup-restore.json").write_text(json.dumps(backup_payload, indent=2),
                                                    encoding="utf-8")
    print(f"\n{passed}/{len(checks)} checks passed")
    return 0 if passed == len(checks) else 1


if __name__ == "__main__":
    raise SystemExit(main())
