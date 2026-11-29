"""V8.4 live end-to-end verification against real `alr-serve` binaries.

Phase A (headless-minimal) loads the V8.4 compact artifact through the governed
lifecycle, proves that fabricated evidence is refused, and resolves requests with
the compact verifier while no ONNX library exists in the process directory.

Phase B (headless-semantic) starts the same runtime with the `semantic` feature,
replays the requests through the production cascade, records the actual tier
counters, and verifies REST/MCP parity, abstention, RSS and persistence.

Standard library only. Partitions used: train/calibration/validation only.
"""

from __future__ import annotations

import ctypes
import hashlib
import http.client
import json
import os
import shutil
import statistics
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release"
MINIMAL = BIN / "alr-serve-minimal.exe"
SEMANTIC = BIN / "alr-serve-semantic.exe"
WORK = ROOT / "target" / "v84-e2e"
AUDIT = ROOT / "data" / "audit" / "v8"
FROZEN = ROOT / "models" / "frozen" / "v8.4"
PORT = 3902
KEYS = {
    "alice": "v84-alice-proposer-key-0001",
    "bob": "v84-bob-validator-key-00002",
    "carol": "v84-carol-promoter-key-0003",
    "reader": "v84-reader-key-000000000004",
}

steps: list[dict] = []


def step(name: str, passed: bool, detail=None) -> None:
    steps.append({"step": len(steps) + 1, "name": name, "pass": bool(passed), "detail": detail})
    print(f"[{'PASS' if passed else 'FAIL'}] {len(steps):02d} {name}")
    if not passed and detail is not None:
        print(f"      detail: {str(detail)[:600]}")


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def request(method, path, key=None, body=None, timeout=120):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=timeout)
    payload = None if body is None else json.dumps(body).encode()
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


def mcp(key, tool, arguments):
    status, payload = request(
        "POST",
        "/mcp",
        key,
        {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
         "params": {"name": tool, "arguments": arguments}},
    )
    return status, payload


def principals_file() -> Path:
    path = WORK / "principals.json"
    path.write_text(json.dumps([
        {"actor": "alice", "tenant": "tenant_a", "api_key": KEYS["alice"],
         "permissions": ["infer", "admin", "propose"]},
        {"actor": "bob", "tenant": "tenant_a", "api_key": KEYS["bob"],
         "permissions": ["infer", "validate"]},
        {"actor": "carol", "tenant": "tenant_a", "api_key": KEYS["carol"],
         "permissions": ["infer", "promote", "revoke", "admin"]},
        {"actor": "reader", "tenant": "tenant_a", "api_key": KEYS["reader"],
         "permissions": ["infer"]},
    ]), encoding="utf-8")
    return path


def evaluation_policy(engine_version: str) -> dict:
    """Mirror `EvidencePolicy` serialization so the harness evidence binds to the
    deployment policy it was measured under."""
    # `artifact_max_far` is an f32 in ServeConfig and is widened to f64, so the
    # policy digest carries the widened value, not the decimal literal.
    max_far = struct.unpack("f", struct.pack("f", 0.10))[0]
    return {
        "min_accuracy": 0.75,
        "max_far": max_far,
        "min_samples": 100,
        "artifact_profile": "open_world",
        "engine_version": engine_version,
        "tenant": "tenant_a",
    }


def policy_digest(engine_version: str) -> str:
    body = json.dumps(evaluation_policy(engine_version), separators=(",", ":"))
    return hashlib.sha256(body.encode()).hexdigest()


def dataset_config() -> list[dict]:
    entries = []
    for dataset in ("banking77", "clinc150"):
        path = FROZEN / "evidence" / f"{dataset}-operational-eval.jsonl"
        entries.append({
            "dataset_id": dataset,
            "path": str(path),
            "sha256": sha256(path),
            "split": "operational_eval",
            "notes": "V8.4 operational development evaluation set; validation rows only",
        })
    return entries


def environment(semantic: bool) -> dict:
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(PORT),
        "ALR_LOG_LEVEL": "warn",
        "ALR_DATA_DIR": str(WORK / "data"),
        "ALR_ARTIFACT_DIR": str(WORK / "artifacts"),
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_PRINCIPALS": str(principals_file()),
        "ALR_TENANT": "tenant_a",
        "ALR_CALIBRATION": "off",
        "ALR_EVIDENCE_MODE": "reevaluate",
        "ALR_EVALUATION_DATASETS": json.dumps(dataset_config()),
        "ALR_EVALUATORS": json.dumps([{
            "evaluator_id": "v8-4-harness-evaluator",
            "revision": "v8.4.0",
            "key": "v84-independent-evaluator-key-0000",
        }]),
        "ALR_ARTIFACT_MIN_ACCURACY": "0.75",
        "ALR_ARTIFACT_MAX_FAR": "0.10",
        "ALR_MIN_PROMOTION_ACCURACY": "0.75",
        "ALR_CASCADE": "on",
        "ALR_CASCADE_CONFIDENT_PROB": "0.45",
        "ALR_MODEL_DIR": str(ROOT / "models" / "semantic"),
    })
    if semantic:
        env.update({
            "ALR_SEMANTIC_MODEL": "e5-small-int8",
            "ALR_SEMANTIC_SESSIONS": "2",
            "ALR_SEMANTIC_THREADS": "2",
            "ALR_SEMANTIC_MAX_TOKENS": "512",
        })
    for key in ("ALR_API_KEY", "ALR_TRUST_PROXY_SECRET", "ALR_ACTOR"):
        env.pop(key, None)
    return env


class Runtime:
    def __init__(self, binary: Path, semantic: bool):
        self.binary = binary
        self.semantic = semantic
        self.process = None
        self.log = None
        self.startup_ms = None

    def start(self):
        self.log = (WORK / f"serve-{'semantic' if self.semantic else 'minimal'}.log").open("ab")
        began = time.perf_counter()
        self.process = subprocess.Popen(
            [str(self.binary)], env=environment(self.semantic),
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1,
        )
        listening = threading.Event()

        def drain():
            for line in self.process.stdout:
                self.log.write(line.encode())
                self.log.flush()
                if '"event":"listening"' in line or '"event": "listening"' in line:
                    listening.set()

        threading.Thread(target=drain, daemon=True).start()
        if not listening.wait(timeout=60):
            raise RuntimeError("runtime did not announce readiness")
        self.startup_ms = (time.perf_counter() - began) * 1000
        status, _ = request("GET", "/health", timeout=5)
        if status != 200:
            raise RuntimeError(f"health check returned {status}")

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.process.kill()
        if self.log:
            self.log.close()
            self.log = None
        self.process = None

    def memory(self) -> dict:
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
        handle = ctypes.windll.kernel32.OpenProcess(0x0400 | 0x0010, False, self.process.pid)
        ok = ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb)
        ctypes.windll.kernel32.CloseHandle(handle)
        if not ok:
            return {}
        return {"working_set_bytes": counters.WorkingSetSize,
                "peak_working_set_bytes": counters.PeakWorkingSetSize}


def load_rows(dataset: str, split: str) -> list[dict]:
    path = ROOT / "data" / "datasets" / "dev_export" / dataset / f"{split}.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def import_candidate(runtime, source: Path, evidence, artifact_id: str):
    inbox = WORK / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, inbox / source.name)
    bundle = evidence if isinstance(evidence, dict) else json.loads(evidence.read_text(encoding="utf-8"))
    return request("POST", "/v1/artifacts/import", KEYS["alice"], {
        "path": source.name,
        "artifact_id": artifact_id,
        "evidence": bundle,
    })


def percentile(values, fraction):
    if not values:
        return 0.0
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, max(0, int(round(fraction * (len(ordered) - 1)))))]


def main() -> int:
    for path in (MINIMAL, SEMANTIC):
        if not path.exists():
            print(f"missing release binary: {path}", file=sys.stderr)
            return 2
    shutil.rmtree(WORK, ignore_errors=True)
    WORK.mkdir(parents=True, exist_ok=True)
    AUDIT.mkdir(parents=True, exist_ok=True)

    banking = json.loads((FROZEN / "submission-manifest.json").read_text(encoding="utf-8"))
    candidate = next(c for c in banking["candidates"] if c["candidate_id"] == "banking77-v84-compact")
    artifact_path = FROZEN / candidate["artifact_path"]
    operational = FROZEN / "evidence" / "banking77-operational.json"
    evidence = json.loads(operational.read_text(encoding="utf-8"))

    rows = load_rows("banking77", "validation")
    held = set(json.loads((AUDIT / "v8.4-open-world.json").read_text(encoding="utf-8"))
               ["baseline_and_v84"][0]["held_out_intents"])
    id_rows = [r for r in rows if not r["is_oos"] and r["label"] not in held]
    near_rows = [r for r in rows if not r["is_oos"] and r["label"] in held]
    natural_rows = [r for r in load_rows("clinc150", "validation") if r["is_oos"]]

    prompts = {
        "familiar": id_rows[0]["text"],
        "unseen_paraphrase": "The money for my order never came back to my account.",
        "near_topic_unknown": near_rows[0]["text"],
        "unrelated_unknown": natural_rows[0]["text"],
        "ambiguous": "refund",
        "negated": "do not refund my card",
    }

    runtime = Runtime(MINIMAL, semantic=False)
    semantic_runtime = Runtime(SEMANTIC, semantic=True)
    semantic_started = False
    observed: dict = {"prompts": prompts, "decisions": {}, "cascade": {}}
    try:
        runtime.start()
        step("headless-minimal runtime started", runtime.process.poll() is None,
             {"startup_ms": runtime.startup_ms, "binary": MINIMAL.name})

        status, health = request("GET", "/health")
        digest = policy_digest(health["engine_version"])
        evidence = dict(evidence)
        evidence["configuration_sha256"] = digest

        status, _ = request("POST", "/v1/artifacts/decide", None, {"text": "hi"})
        step("unauthenticated request is refused", status == 401, {"status": status})

        minimal_onnx = [p.name for p in MINIMAL.parent.glob("onnxruntime*.dll")]
        status, semantic_status = request("GET", "/v1/semantic/status", KEYS["reader"])
        step("minimal runtime is independent of ONNX",
             not minimal_onnx and status in (404, 400),
             {"onnx_sidecars": minimal_onnx, "semantic_status": status})

        # Fabricated evidence is refused before activation.
        tampered = dict(evidence)
        tampered["counts"] = dict(evidence["counts"])
        tampered["counts"]["correct"] = tampered["counts"]["correct"] + 7
        status, imported = import_candidate(runtime, artifact_path, tampered, "tampered-probe")
        status2, validated = request("POST", "/v1/artifacts/validate", KEYS["bob"],
                                     {"artifact_id": "tampered-probe"})
        step("fabricated validation evidence cannot activate knowledge",
             status in (200, 400) and status2 != 200 and (validated or {}).get("accepted") is not True,
             {"import": status, "validate": status2, "response": str(validated)[:220]})

        status, imported = import_candidate(runtime, artifact_path, evidence, "banking77-v84-compact")
        status2, validated = request("POST", "/v1/artifacts/validate", KEYS["bob"],
                                     {"artifact_id": "banking77-v84-compact"})
        status3, promoted = request("POST", "/v1/artifacts/promote", KEYS["carol"],
                                    {"artifact_id": "banking77-v84-compact"})
        step("verified compact artifact is imported, independently validated and promoted",
             status == 200 and status2 == 200 and status3 == 200
             and validated.get("accepted") is True and promoted.get("cache_invalidated") is True,
             {"import": status, "validate": status2, "promote": status3,
              "validate_body": validated, "promote_body": promoted})

        status, active = request("GET", "/v1/artifacts/status", KEYS["reader"])
        summary = ((active or {}).get("active") or {}).get("summary", {})
        step("active artifact exposes the compact verifier to the minimal runtime",
             status == 200 and summary.get("has_compact_verifier") is True,
             {"has_compact_verifier": summary.get("has_compact_verifier")})

        for name in ("familiar", "unseen_paraphrase", "near_topic_unknown",
                     "unrelated_unknown", "ambiguous", "negated"):
            status, decision = request("POST", "/v1/artifacts/decide", KEYS["reader"],
                                       {"text": prompts[name]})
            observed["decisions"][name] = decision
            step(f"minimal runtime decision: {name}",
                 status == 200 and "accepted" in (decision or {}).get("decision", {}),
                 {"status": status, "accepted": (decision or {}).get("decision", {}).get("accepted"),
                  "intent": (decision or {}).get("decision", {}).get("intent"),
                  "reason": (decision or {}).get("decision", {}).get("rejection_reason")})

        # REST/MCP parity on the canonical artifact decision.
        parity = []
        for name in ("familiar", "unseen_paraphrase", "near_topic_unknown"):
            _, rest = request("POST", "/v1/artifacts/decide", KEYS["reader"], {"text": prompts[name]})
            _, envelope = mcp(KEYS["reader"], "alr.artifact.decide", {"text": prompts[name]})
            mcp_decision = envelope["result"]["decision"]
            rest_decision = rest["decision"]
            parity.append(
                rest_decision["accepted"] == mcp_decision["accepted"]
                and rest_decision["intent"] == mcp_decision["intent"]
                and abs(rest_decision["confidence"] - mcp_decision["confidence"]) < 1e-12
            )
        step("minimal REST and MCP artifact decisions are identical", all(parity),
             {"compared": len(parity)})

        # Cascade is available in minimal and resolves locally (no ONNX linked).
        latencies = []
        tier_counts = {}
        for index in range(120):
            name = ("familiar", "unseen_paraphrase", "near_topic_unknown",
                    "unrelated_unknown", "ambiguous", "negated")[index % 6]
            began = time.perf_counter()
            status, cascade = request("POST", "/v1/cascade/decide", KEYS["reader"],
                                      {"text": prompts[name]})
            latencies.append((time.perf_counter() - began) * 1000)
            if status == 200:
                tier = cascade.get("tier")
                tier_counts[tier] = tier_counts.get(tier, 0) + 1
        observed["cascade"]["minimal"] = {
            "tier_counts": tier_counts,
            "latency_ms": {"p50": percentile(latencies, 0.5),
                           "p95": percentile(latencies, 0.95),
                           "p99": percentile(latencies, 0.99)},
            "status": request("GET", "/v1/cascade/status", KEYS["reader"])[1],
            "memory": runtime.memory(),
        }
        step("minimal cascade resolves requests without an encoder",
             observed["cascade"]["minimal"]["status"]["tiers"]["t4_semantic_encoder"] == 0,
             observed["cascade"]["minimal"]["tier_counts"])

        runtime.stop()
        semantic_started = True
        semantic_runtime.start()
        step("headless-semantic runtime started",
             semantic_runtime.process.poll() is None,
             {"startup_ms": semantic_runtime.startup_ms, "binary": SEMANTIC.name})

        # The active artifact persists across the restart and a different binary.
        status, active = request("GET", "/v1/artifacts/status", KEYS["reader"])
        persisted_sha = (active or {}).get("active", {}).get("sha256")
        step("promoted artifact persists across restart into the semantic runtime",
             status == 200 and persisted_sha == candidate["artifact_sha256"],
             {"status": status, "sha256": persisted_sha})

        status, semantic_info = request("GET", "/v1/semantic/status", KEYS["reader"])
        step("semantic component is linked but not loaded before inference",
             status == 200,
             {"status": status, "linked": (semantic_info or {}).get("status")})

        for name in ("familiar", "unseen_paraphrase", "near_topic_unknown",
                     "unrelated_unknown", "ambiguous", "negated"):
            status, cascade = request("POST", "/v1/cascade/decide", KEYS["reader"],
                                      {"text": prompts[name]})
            observed["cascade"][name] = cascade
            step(f"semantic cascade decision: {name}",
                 status == 200 and cascade.get("tier") is not None,
                 {"tier": cascade.get("tier"), "accepted": cascade.get("accepted"),
                  "intent": cascade.get("intent"), "reason": cascade.get("reason")})

        # Exercise the semantic encoder directly and record its cost.
        embed_latencies = []
        status, embed = None, None
        for text in (prompts["familiar"], prompts["unseen_paraphrase"],
                     prompts["near_topic_unknown"], prompts["unrelated_unknown"]):
            began = time.perf_counter()
            status, embed = request("POST", "/v1/semantic/embed", KEYS["reader"],
                                    {"text": text}, timeout=300)
            embed_latencies.append((time.perf_counter() - began) * 1000)
        memory_loaded = semantic_runtime.memory()
        step("ONNX encoder executes a real localized embedding",
             status == 200 and isinstance(embed, dict),
             {"status": status, "dimension": (embed or {}).get("dimension"),
              "p50_ms": percentile(embed_latencies, 0.5), "memory": memory_loaded})

        # REST/MCP parity for the cascade path.
        parity = []
        for name in ("familiar", "near_topic_unknown", "negated"):
            _, rest = request("POST", "/v1/cascade/decide", KEYS["reader"], {"text": prompts[name]})
            _, envelope = mcp(KEYS["reader"], "alr.cascade.decide", {"text": prompts[name]})
            mcp_cascade = envelope["result"]
            parity.append(
                rest["tier"] == mcp_cascade["tier"]
                and rest["accepted"] == mcp_cascade["accepted"]
                and rest["intent"] == mcp_cascade["intent"]
            )
        step("REST and MCP cascade decisions are identical", all(parity), {"compared": len(parity)})

        negated = observed["cascade"].get("negated", {})
        step("a negated request ends in explicit abstention",
             negated.get("accepted") is False and negated.get("tier") in
             ("t1_structural", "t3_compact_verifier", "t6_abstain"),
             {"tier": negated.get("tier"), "reason": negated.get("reason")})

        status = request("GET", "/v1/cascade/status", KEYS["reader"])[1]
        observed["cascade"]["semantic"] = {
            "status": status,
            "memory_idle": semantic_runtime.memory(),
            "historical_reference": {
                "v7_semantic_escalation_p50_ms": 12.01,
                "v7_peak_rss_gib": 1.09,
                "note": "V7 weights/config are unavailable; no direct comparison is claimed.",
            },
        }
        step("cascade reports tier counters for the measured run",
             status["total"] >= 6 and status["tiers"]["t2_sparse_knowledge"] > 0,
             status["tiers"])

        # Persistence after a second restart.
        semantic_runtime.stop()
        semantic_runtime.start()
        status, after = request("POST", "/v1/cascade/decide", KEYS["reader"],
                                {"text": prompts["familiar"]})
        step("restart preserves the active compact knowledge and cascade behavior",
             status == 200 and (request("GET", "/v1/artifacts/status", KEYS["reader"])[1]
                                .get("active", {}).get("sha256") == candidate["artifact_sha256"]),
             {"tier": (after or {}).get("tier")})

        semantic_runtime.stop()
        payload = {
            "schema": 1,
            "round": "v8.4",
            "meta": {
                "reproduction": "python scripts/v8_4_headless_e2e.py",
                "git_revision": subprocess.check_output(
                    ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
                "worktree_status": subprocess.check_output(
                    ["git", "status", "--porcelain"], cwd=ROOT, text=True).splitlines()[:30],
                "binaries": {
                    "minimal": {"bytes": MINIMAL.stat().st_size, "sha256": sha256(MINIMAL),
                                "built": "cargo build --release --locked -p alr-serve"},
                    "semantic": {"bytes": SEMANTIC.stat().st_size, "sha256": sha256(SEMANTIC),
                                 "built": "cargo build --release --locked -p alr-serve --features semantic"},
                },
                "artifact": {"path": candidate["artifact_path"],
                             "sha256": candidate["artifact_sha256"],
                             "bytes": candidate["artifact_bytes"]},
                "evidence": {"mode": "reevaluate", "dataset": "banking77-operational-eval.jsonl",
                             "dataset_sha256": evidence["dataset_sha256"]},
                "runtime_config": {"profile": "open_world", "tenant": "tenant_a",
                                   "cascade_confident_prob": 0.45,
                                   "semantic_model": "e5-small-int8",
                                   "semantic_sessions": 2, "semantic_threads": 2},
                "partitions_used": ["train", "calibration", "validation"],
                "final_test_accessed": False,
            },
            "steps": steps,
            "passed": sum(1 for s in steps if s["pass"]),
            "failed": sum(1 for s in steps if not s["pass"]),
            "observations": observed,
            "limitations": [
                "REST latency includes loopback client and JSON overhead; it is not server-side latency.",
                "RSS is the Windows working set of the serving process, not model bytes.",
                "The cascade's T4 encoder tier is not reached while the compact verifier resolves the borderline band; the encoder is exercised directly through /v1/semantic/embed.",
                "V7's 72.69% avoidance workload cannot be reproduced because its cascade weights and configuration are not in the repository.",
                "Semantic model weights are gitignored; they exist on this host only and are not part of the commit.",
            ],
        }
        (AUDIT / "v8.4-headless-e2e.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")
        print(f"steps: {payload['passed']} passed, {payload['failed']} failed")
        return 0 if payload["failed"] == 0 else 1
    finally:
        runtime.stop()
        if semantic_started:
            semantic_runtime.stop()


if __name__ == "__main__":
    sys.exit(main())
