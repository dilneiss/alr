"""V8.9 Track E: S0-S5 Runtime Profile Characterization including Real Local ONNX S5.

Measures all 6 operational profiles (S0 cold -> S5 real local ONNX e5-small/e5-small-int8)
against frozen `alr-serve-minimal.exe` and `alr-serve-semantic.exe`.
Outputs machine-readable evidence to `data/audit/v8/v8.9-runtime-profiles.json`.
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
ADMIN_KEY = "v89-prof-admin-000001"
PROPOSER_KEY = "v89-prof-prop-0000002"
VALIDATOR_KEY = "v89-prof-val-0000003"
PROMOTER_KEY = "v89-prof-prom-0000004"
READER_KEY = "v89-prof-reader-00005"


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


def get_rss_bytes(proc: subprocess.Popen) -> int:
    if os.name != "nt":
        return 0
    psapi = ctypes.WinDLL("psapi", use_last_error=True)
    pmc = PROCESS_MEMORY_COUNTERS()
    pmc.cb = ctypes.sizeof(pmc)
    if psapi.GetProcessMemoryInfo(int(proc._handle), ctypes.byref(pmc), pmc.cb):
        return int(pmc.WorkingSetSize)
    return 0


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def req(port: int, method: str, path: str, key: str | None = None, body: dict | None = None) -> tuple[int, dict, float]:
    t0 = time.perf_counter()
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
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


def start_serve(binary: Path, port: int, data_dir: Path, principals: Path, datasets_json: Path, extra_env: dict[str, str]) -> subprocess.Popen:
    if data_dir.exists():
        shutil.rmtree(data_dir)
    data_dir.mkdir(parents=True, exist_ok=True)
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
    env.update(extra_env)
    proc = subprocess.Popen([str(binary)], env=env, cwd=str(ROOT), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.time() + 15.0
    while time.time() < deadline:
        if proc.poll() is not None:
            o, e = proc.communicate(timeout=5)
            raise RuntimeError(f"early exit rc={proc.returncode}: {e}\n{o}")
        try:
            st, _, _ = req(port, "GET", "/health")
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


def measure_batch(port: int, path: str, body: dict, n: int = 200) -> dict:
    lats: list[float] = []
    tiers: dict[str, int] = {}
    ok = 0
    for _ in range(n):
        st, b, dt = req(port, "POST", path, READER_KEY, body)
        if st == 200:
            ok += 1
            lats.append(dt)
            t = str(b.get("tier") or b.get("profile") or "ok")
            tiers[t] = tiers.get(t, 0) + 1
    lats.sort()
    pct = lambda q: round(lats[int((len(lats) - 1) * q)], 4) if lats else None
    return {"n": n, "ok": ok, "tiers": tiers, "p50_ms": pct(0.50), "p95_ms": pct(0.95), "p99_ms": pct(0.99)}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--minimal", default=str(ROOT / "target" / "v89-frozen" / "alr-serve-minimal.exe"))
    parser.add_argument("--semantic", default=str(ROOT / "target" / "v89-frozen" / "alr-serve-semantic.exe"))
    parser.add_argument("--out", default=str(AUDIT / "v8.9-runtime-profiles.json"))
    args = parser.parse_args()

    minimal_bin = Path(args.minimal).resolve()
    semantic_bin = Path(args.semantic).resolve()
    work = ROOT / "target" / "v89-profiles"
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
    art_closed = fixtures / "art_closed.alrka"
    art_a = fixtures / "art_a.alrka"

    principals = work / "principals.json"
    principals.write_text(json.dumps([
        {"actor": "admin", "tenant": "tenant_a", "api_key": ADMIN_KEY, "permissions": ["infer", "admin"]},
        {"actor": "proposer", "tenant": "tenant_a", "api_key": PROPOSER_KEY, "permissions": ["infer", "propose"]},
        {"actor": "validator", "tenant": "tenant_a", "api_key": VALIDATOR_KEY, "permissions": ["infer", "validate"]},
        {"actor": "promoter", "tenant": "tenant_a", "api_key": PROMOTER_KEY, "permissions": ["infer", "promote"]},
        {"actor": "reader", "tenant": "tenant_a", "api_key": READER_KEY, "permissions": ["infer"]},
    ]), encoding="utf-8")

    profiles: list[dict] = []

    def must_200(res: tuple[int, dict, float], label: str) -> tuple[int, dict]:
        if res[0] != 200:
            raise RuntimeError(f"{label} failed: status={res[0]} body={res[1]}")
        return (res[0], res[1])

    # S0: Cold headless minimal, no promoted artifact
    p0 = start_serve(minimal_bin, 4010, work / "s0", principals, datasets_json, {})
    try:
        rss_s0 = get_rss_bytes(p0)
        b_s0 = measure_batch(4010, "/v1/cascade/decide", {"text": "refund please"}, 100)
        profiles.append({"profile": "S0_cold_minimal", "binary": minimal_bin.name, "rss_bytes": rss_s0, "decision_batch": b_s0})
    finally:
        stop_serve(p0)

    # S1: Closed-world artifact only (closed-world profile accepts known classes, does not enforce OOS FAR)
    p1 = start_serve(
        minimal_bin,
        4011,
        work / "s1",
        principals,
        datasets_json,
        {"ALR_ARTIFACT_PROFILE": "closed_world", "ALR_ARTIFACT_MAX_FAR": "1.0"},
    )
    try:
        inbox = work / "s1" / "artifacts" / "inbox"
        inbox.mkdir(parents=True, exist_ok=True)
        shutil.copy2(art_closed, inbox / "a.alrka")
        must_200(req(4011, "POST", "/v1/artifacts/import", ADMIN_KEY, {"path": "a.alrka", "artifact_id": "s1-a"}), "s1 import")
        must_200(req(4011, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {"artifact_id": "s1-a"}), "s1 validate")
        must_200(req(4011, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": "s1-a"}), "s1 promote")
        rss_s1 = get_rss_bytes(p1)
        b_s1 = measure_batch(4011, "/v1/artifacts/decide", {"text": "refund please"}, 200)
        profiles.append({"profile": "S1_closed_world_artifact", "binary": minimal_bin.name, "rss_bytes": rss_s1, "decision_batch": b_s1})
    finally:
        stop_serve(p1)

    # S2 & S3: Open-world artifact + Cascade T0 cache warm-up + OOS check
    p2 = start_serve(minimal_bin, 4012, work / "s2", principals, datasets_json, {"ALR_ARTIFACT_PROFILE": "open_world"})
    try:
        inbox = work / "s2" / "artifacts" / "inbox"
        inbox.mkdir(parents=True, exist_ok=True)
        shutil.copy2(art_a, inbox / "a.alrka")
        must_200(req(4012, "POST", "/v1/artifacts/import", ADMIN_KEY, {"path": "a.alrka", "artifact_id": "s2-a"}), "s2 import")
        must_200(req(4012, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {"artifact_id": "s2-a"}), "s2 validate")
        must_200(req(4012, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": "s2-a"}), "s2 promote")
        b_s2 = measure_batch(4012, "/v1/artifacts/decide", {"text": "refund please"}, 200)
        _, oos_b2, _ = req(4012, "POST", "/v1/cascade/decide", READER_KEY, {"text": "order pepperoni pizza"})
        # S3: Cascade warm T0 cache
        req(4012, "POST", "/v1/cascade/decide", READER_KEY, {"text": "refund please"})
        b_s3 = measure_batch(4012, "/v1/cascade/decide", {"text": "refund please"}, 300)
        rss_s3 = get_rss_bytes(p2)
        profiles.append({
            "profile": "S2_open_world_artifact",
            "binary": minimal_bin.name,
            "rss_bytes": rss_s3,
            "ood_abstained": not oos_b2.get("accepted", True),
            "decision_batch": b_s2,
        })
        profiles.append({
            "profile": "S3_cascade_t0_and_t2",
            "binary": minimal_bin.name,
            "rss_bytes": rss_s3,
            "decision_batch": b_s3,
        })
    finally:
        stop_serve(p2)

    # S4: Knowledge skills + Learning + Reference Teacher enabled
    ref_corpus = ROOT / "models" / "frozen" / "v8.5" / "teacher-evidence" / "reference-corpus.jsonl"
    p4 = start_serve(
        minimal_bin,
        4014,
        work / "s4",
        principals,
        datasets_json,
        {
            "ALR_LEARNING": "on",
            "ALR_TEACHER": "on",
            "ALR_TEACHER_PROVIDER": "local_reference",
            "ALR_TEACHER_CORPUS": str(ref_corpus),
            "ALR_TEACHER_TENANTS": "tenant_a",
        },
    )
    try:
        _, bp4 = must_200(req(4014, "POST", "/v1/knowledge/proposals", PROPOSER_KEY, {
            "skill_id": "sk-refund",
            "intent": "refund",
            "domain": "support",
            "examples": [
                {"text": "refund order money back", "label": "refund"},
                {"text": "need full refund for order", "label": "refund"},
                {"text": "order pepperoni pizza", "label": "other"},
                {"text": "sunny weather forecast", "label": "other"},
            ],
            "positive_checks": ["refund order money back", "need full refund for order"],
            "negative_checks": ["order pepperoni pizza", "sunny weather forecast"],
        }), "s4 sk propose")
        v4 = int(bp4.get("version", 1))
        must_200(req(4014, "POST", "/v1/knowledge/validate", VALIDATOR_KEY, {"skill_id": "sk-refund", "version": v4}), "s4 sk validate")
        must_200(req(4014, "POST", "/v1/knowledge/promote", PROMOTER_KEY, {"skill_id": "sk-refund", "version": v4}), "s4 sk promote")
        b_s4 = measure_batch(4014, "/v1/cascade/decide", {"text": "refund order money back"}, 200)
        st_noul, b_noul, dt_noul = req(4014, "POST", "/v1/dynamic/noul", READER_KEY, {"state": "Door is locked. Guard confirmed door is not locked.", "question": "Is door locked?", "proposition": "Door is locked."})
        rss_s4 = get_rss_bytes(p4)
        profiles.append({
            "profile": "S4_skills_learning_teacher_minimal",
            "binary": minimal_bin.name,
            "rss_bytes": rss_s4,
            "decision_batch": b_s4,
            "dynamic_noul_status": st_noul,
            "dynamic_noul_outcome": b_noul.get("decision_state") or b_noul.get("state"),
            "dynamic_noul_ms": round(dt_noul, 3),
        })
    finally:
        stop_serve(p4)

    # S5: REAL Local ONNX Semantic Builds (both e5-small-int8 and e5-small verified on disk!)
    for slug, port in (("e5-small-int8", 4015), ("e5-small", 4016)):
        d_sem = work / f"s5_{slug}"
        p5 = start_serve(
            semantic_bin,
            port,
            d_sem,
            principals,
            datasets_json,
            {
                "ALR_LEARNING": "on",
                "ALR_TEACHER": "off",
                "ALR_SEMANTIC_MODEL": slug,
                "ALR_SEMANTIC_THREADS": "4",
                "ALR_SEMANTIC_SESSIONS": "1",
                "ALR_SEMANTIC_ESCALATION": "on",
                "ALR_SEMANTIC_ACCEPT_SIM": "0.60",
            },
        )
        try:
            # Promote skill so T4 semantic tier can match/abstain against real candidate labels!
            _, bp5 = must_200(req(port, "POST", "/v1/knowledge/proposals", PROPOSER_KEY, {
                "skill_id": "sk-pin",
                "intent": "pin_reset",
                "domain": "support",
                "examples": [
                    {"text": "reset forgotten card pin number", "label": "pin_reset"},
                    {"text": "unlock forgotten debit card pin", "label": "pin_reset"},
                    {"text": "order cheese pizza", "label": "other"},
                    {"text": "check forecast weather", "label": "other"},
                ],
                "positive_checks": ["reset forgotten card pin number", "unlock forgotten debit card pin"],
                "negative_checks": ["order cheese pizza", "check forecast weather"],
            }), f"s5 {slug} propose")
            v5 = int(bp5.get("version", 1))
            must_200(req(port, "POST", "/v1/knowledge/validate", VALIDATOR_KEY, {"skill_id": "sk-pin", "version": v5}), f"s5 {slug} validate")
            must_200(req(port, "POST", "/v1/knowledge/promote", PROMOTER_KEY, {"skill_id": "sk-pin", "version": v5}), f"s5 {slug} promote")

            rss_before = get_rss_bytes(p5)
            st_st, b_st, _ = req(port, "GET", "/v1/semantic/status", READER_KEY)
            st_em1, b_em1, dt_cold = req(port, "POST", "/v1/semantic/embed", READER_KEY, {"text": "cannot remember my debit card passcode", "mode": "query"})
            st_em2, _, dt_warm = req(port, "POST", "/v1/semantic/embed", READER_KEY, {"text": "cannot remember my debit card passcode", "mode": "query"})

            embed_lats = []
            for i in range(15):
                st_i, _, dt_i = req(port, "POST", "/v1/semantic/embed", READER_KEY, {"text": f"replace damaged credit card request {i}", "mode": "query"})
                if st_i == 200:
                    embed_lats.append(dt_i)
            embed_lats.sort()
            # Paraphrase escalation test (lexical overlap minimal -> T4 semantic)
            st_t4, b_t4, dt_t4 = req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "cannot recall secret banking passcode"})
            st_oos4, b_oos4, _ = req(port, "POST", "/v1/cascade/decide", READER_KEY, {"text": "chocolate cake baking recipe ovens"})
            rss_after = get_rss_bytes(p5)
            profiles.append({
                "profile": f"S5_local_onnx_{slug}",
                "binary": semantic_bin.name,
                "binary_sha256": sha256_file(semantic_bin),
                "model_slug": slug,
                "semantic_status_http": st_st,
                "semantic_status": b_st,
                "rss_before_load_bytes": rss_before,
                "rss_after_load_bytes": rss_after,
                "rss_after_load_mib": round(rss_after / (1024 * 1024), 3),
                "embed_first_call_ms": round(dt_cold, 3),
                "embed_second_call_ms": round(dt_warm, 3),
                "embed_dim": b_em1.get("dimension") if st_em1 == 200 else None,
                "embed_15_p50_ms": round(embed_lats[len(embed_lats) // 2], 3) if embed_lats else None,
                "embed_15_p99_ms": round(embed_lats[-1], 3) if embed_lats else None,
                "paraphrase_cascade": {"http": st_t4, "tier": b_t4.get("tier"), "accepted": b_t4.get("accepted"), "intent": b_t4.get("intent"), "ms": round(dt_t4, 3)},
                "ood_cascade": {"http": st_oos4, "tier": b_oos4.get("tier"), "accepted": b_oos4.get("accepted")},
            })
        finally:
            stop_serve(p5)

    report = {
        "schema": 1,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "profiles": profiles,
    }
    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps({"profiles_measured": len(profiles)}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
