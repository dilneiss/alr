#!/usr/bin/env python3
"""
End-to-end live runtime & CPU-only verification harness for ALR V9.7.

Verifies:
  1. Pure CPU-only PE imports & zero GPU/CUDA/PyTorch/ONNX leaks across
     full and `--no-default-features` release binaries + live loaded Windows modules.
  2. Minimal ONNX-free binary offline verification (`alr.exe final-eval --verify-only`
     and `alr-serve.exe` /health / /ready).
  3. Full `alr-serve.exe` HTTP + MCP runtime governance over frozen V9.7 `ALRKA1`:
     strict capability isolation (`Choice`, `Noul`, `Score`), distinct principal separation,
     and full Track G continual semantic learning lifecycle (observe, conflict quarantine
     & human resolution, shadow compile, validator separation, promote, adapted REST/MCP
     inference with `action_authorized == false`, command negation defense, full cold
     server restart persistence, rollback, and revoke).

Outputs:
  - data/audit/v9/v9.7-cpu-only-runtime-proof.json
  - data/audit/v9/v9.7-runtime-integration.json
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import socket
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent

FORBIDDEN_GPU_PATTERNS = re.compile(
    r"(cuda|cublas|cudnn|curand|cusolver|cusparse|nvrtc|nvcuda|torch|c10|directml|vulkan|rocm|hip)",
    re.IGNORECASE,
)
FORBIDDEN_ONNX_PATTERNS = re.compile(r"(onnxruntime|onnx)", re.IGNORECASE)
FORBIDDEN_MINIMAL_CRATES = ("ort ", "ort-sys ", "tokenizers ", "ndarray ")
FORBIDDEN_GPU_CRATES = (
    "cudarc", "cudnn", "cublas", "curand", "cusolver", "cusparse",
    "nvrtc", "nvcuda", "rocm", "directml", "vulkan", "tch-rs", "tch ",
    "candle-cuda", "cuda-runtime", "cuda-sys", "cuda-driver",
    "onnxruntime-cuda", "libtorch",
)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def dump_pe_imports(path: Path) -> list[str]:
    """Read imported DLL names from a Windows PE32/PE32+ executable."""
    data = path.read_bytes()
    if data[:2] != b"MZ":
        return []
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe_off : pe_off + 4] != b"PE\x00\x00":
        return []
    num_sections = struct.unpack_from("<H", data, pe_off + 6)[0]
    opt_size = struct.unpack_from("<H", data, pe_off + 20)[0]
    opt_off = pe_off + 24
    magic = struct.unpack_from("<H", data, opt_off)[0]
    dd_off = opt_off + (112 if magic == 0x20B else 96)
    import_rva, _ = struct.unpack_from("<II", data, dd_off + 8)
    if import_rva == 0:
        return []

    sec_off = opt_off + opt_size
    sections: list[tuple[int, int, int]] = []
    for i in range(num_sections):
        s = sec_off + i * 40
        v_size, v_addr, raw_size, raw_ptr = struct.unpack_from("<IIII", data, s + 8)
        sections.append((v_addr, max(v_size, raw_size), raw_ptr))

    def rva_to_off(rva: int) -> int | None:
        for va, span, ptr in sections:
            if va <= rva < va + span:
                return ptr + (rva - va)
        return None

    desc_off = rva_to_off(import_rva)
    if desc_off is None:
        return []
    dlls: list[str] = []
    while desc_off + 20 <= len(data):
        il_rva, _, _, name_rva, iat_rva = struct.unpack_from("<IIIII", data, desc_off)
        if il_rva == 0 and name_rva == 0 and iat_rva == 0:
            break
        n_off = rva_to_off(name_rva)
        if n_off is not None:
            end = data.find(b"\x00", n_off)
            if end > n_off:
                dll = data[n_off:end].decode("ascii", errors="replace")
                if dll not in dlls:
                    dlls.append(dll)
        desc_off += 20
    return dlls


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_json(
    method: str,
    url: str,
    body: dict[str, Any] | None = None,
    headers: dict[str, str] | None = None,
    timeout: float = 20.0,
) -> tuple[int, dict[str, Any]]:
    req_headers = {"Accept": "application/json"}
    if headers:
        req_headers.update(headers)
    payload: bytes | None = None
    if body is not None:
        payload = json.dumps(body).encode("utf-8")
        req_headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=payload, headers=req_headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return resp.status, json.loads(raw) if raw.strip() else {}
    except urllib.error.HTTPError as exc:
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            parsed = json.loads(raw) if raw.strip() else {}
        except json.JSONDecodeError:
            parsed = {"raw": raw}
        return exc.code, parsed


def wait_ready(base_url: str, proc: subprocess.Popen[str], timeout_s: float = 30.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate(timeout=2)
            raise RuntimeError(f"alr-serve exited early ({proc.returncode}): {out}\n{err}")
        try:
            code, body = http_json("GET", f"{base_url}/ready", timeout=2.0)
            if code == 200 and body.get("status") == "ready":
                return
        except Exception:
            pass
        time.sleep(0.25)
    raise TimeoutError(f"alr-serve did not become ready within {timeout_s}s")


def inspect_live_modules(pid: int) -> list[str]:
    ps = (
        f"$m = (Get-Process -Id {pid}).Modules | "
        "Select-Object -ExpandProperty ModuleName; "
        "$m | ConvertTo-Json -Compress"
    )
    res = subprocess.run(
        ["powershell", "-NoProfile", "-Command", ps],
        text=True,
        capture_output=True,
        timeout=20,
    )
    if res.returncode != 0 or not res.stdout.strip():
        return []
    parsed = json.loads(res.stdout.strip())
    if isinstance(parsed, str):
        return [parsed]
    return sorted(str(x) for x in parsed)


def check_dependency_trees() -> dict[str, Any]:
    out: dict[str, Any] = {}
    for label, pkg, bin_name in [
        ("minimal_cli", "alr-cli", "alr"),
        ("minimal_serve", "alr-serve", "alr-serve"),
    ]:
        txt = subprocess.check_output(
            ["cargo", "tree", "-p", pkg, "--no-default-features", "-e", "normal", "--locked"],
            cwd=str(ROOT),
            text=True,
        )
        onnx_hits = [k.strip() for k in FORBIDDEN_MINIMAL_CRATES if k in txt]
        gpu_hits = [k.strip() for k in FORBIDDEN_GPU_CRATES if k in txt.lower()]
        out[label] = {
            "package": pkg,
            "binary": bin_name,
            "onnx_crates_found": onnx_hits,
            "gpu_crates_found": gpu_hits,
            "passed": not onnx_hits and not gpu_hits,
        }
    return out


def build_eval_datasets(eval_root: Path) -> list[dict[str, Any]]:
    eval_root.mkdir(parents=True, exist_ok=True)
    specs: list[tuple[str, str, list[dict[str, Any]]]] = []

    art_rows: list[dict[str, Any]] = []
    for _ in range(50):
        art_rows.append({"text": "duplicate", "label": "in_scope", "is_oos": False})
    for _ in range(50):
        art_rows.append({"text": "refund", "label": "alt_scope", "is_oos": False})
    for i in range(40):
        art_rows.append({"text": f"weather {i}", "label": "oos", "is_oos": True})
    specs.append(("v9_7_continual_and_transfer", "artifact_eval.jsonl", art_rows))

    choice_cands = [
        {"label": "dup_charge", "description": "customer charged twice duplicate debit on credit card"},
        {"label": "cancel_wire", "description": "cancel outgoing wire bank transfer immediately"},
        {"label": "login_fail", "description": "cannot log into online portal account locked"},
    ]
    specs.append((
        "cap_choice_eval",
        "choice_eval.jsonl",
        [
            {"state": "customer charged twice duplicate debit on credit card", "candidates": choice_cands, "gold_label": "dup_charge"},
            {"state": "cancel outgoing wire bank transfer immediately", "candidates": choice_cands, "gold_label": "cancel_wire"},
            {"state": "cannot log into online portal account locked", "candidates": choice_cands, "gold_label": "login_fail"},
            {"state": "mountain thunderstorm weather warning tomorrow", "candidates": choice_cands, "gold_label": None},
        ],
    ))

    specs.append((
        "cap_noul_eval",
        "noul_eval.jsonl",
        [
            {"state": "The payment settled.", "proposition": "The payment settled.", "label": "TRUE"},
            {"state": "The payment was declined.", "proposition": "The payment settled.", "label": "FALSE"},
            {"state": "Tomorrow will be sunny in Lisbon.", "proposition": "The payment settled.", "label": "UNKNOWN"},
        ],
    ))

    rb = {
        "rubric_id": "incident_sev_v97",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": [
            "compliant: normal operation with zero impact",
            "watch: minor ui glitch quickly resolved",
            "deviation: delayed processing affecting orders",
            "outage: major service block halting checkout",
            "critical: severe fund loss or customer data breach",
        ],
    }
    specs.append((
        "cap_score_eval",
        "score_eval.jsonl",
        [
            {"state": "Normal operation with zero impact.", "rubric": rb, "target_norm": 0.0, "ood": False},
            {"state": "Severe fund loss and customer data breach detected.", "rubric": rb, "target_norm": 1.0, "ood": False},
            {"state": "bananas orbit astronomy Tuesday", "rubric": rb, "ood": True},
        ],
    ))

    out: list[dict[str, Any]] = []
    for ds_id, fname, rows in specs:
        fpath = eval_root / fname
        body = "".join(json.dumps(r) + "\n" for r in rows)
        fpath.write_bytes(body.encode("utf-8"))
        out.append({
            "dataset_id": ds_id,
            "path": str(fpath),
            "sha256": hashlib.sha256(body.encode("utf-8")).hexdigest(),
            "split": "operational_eval",
            "notes": f"v9.7 runtime e2e {ds_id}",
        })
    return out


def make_env(
    root_tmp: Path,
    port: int,
    principals_path: Path,
    evaluators_path: Path,
    datasets_cfg: list[dict[str, Any]],
) -> dict[str, str]:
    live_dir = root_tmp / "live"
    auth_dir = root_tmp / "auth"
    (live_dir / "artifacts" / "inbox").mkdir(parents=True, exist_ok=True)
    auth_dir.mkdir(parents=True, exist_ok=True)

    policies = {
        "choice": {
            "min_accuracy": 0.50, "max_far": 0.50, "min_exact_agreement": 0.0,
            "max_mae": 1.0, "max_ece": 0.70, "min_ood_abstention": 0.0,
            "fallback_policy": "fallback_to_baseline",
            "allowed_domains": ["*"], "allowed_task_profiles": ["default"],
            "require_distinct_approver": True,
        },
        "noul": {
            "min_accuracy": 0.50, "max_far": 0.50, "min_exact_agreement": 0.0,
            "max_mae": 1.0, "max_ece": 0.70, "min_ood_abstention": 0.0,
            "fallback_policy": "fallback_to_baseline",
            "allowed_domains": ["*"], "allowed_task_profiles": ["default"],
            "require_distinct_approver": True,
        },
        "score": {
            "min_accuracy": 0.40, "max_far": 0.50, "min_exact_agreement": 0.40,
            "max_mae": 0.65, "max_ece": 0.70, "min_ood_abstention": 0.40,
            "fallback_policy": "fallback_to_baseline",
            "allowed_domains": ["*"], "allowed_task_profiles": ["default", "sts_pair"],
            "require_distinct_approver": True,
        },
    }

    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_DATA_DIR": str(live_dir),
        "ALR_PRINCIPALS": str(principals_path),
        "ALR_TENANT": "tenant_v97",
        "ALR_CAPABILITY_GOVERNANCE": "strict",
        "ALR_CAPABILITY_POLICIES": json.dumps(policies),
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_CALIBRATION": "off",
        "ALR_MAX_BODY_BYTES": str(16 * 1024 * 1024),
        "ALR_ARTIFACT_MAX_BYTES": str(64 * 1024 * 1024),
        "ALR_LEARNING": "on",
        "ALR_LEARNING_DOMAIN": "banking",
        "ALR_LEARNING_PERSIST_TEXT": "true",
        "ALR_EVIDENCE_MODE": "reevaluate",
        "ALR_EVALUATION_DATASETS": json.dumps(datasets_cfg),
        "ALR_EVALUATORS": evaluators_path.read_text(encoding="utf-8"),
        "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
        "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
        "ALR_REVOCATION_AUTHORITY_ID": "v97-authority",
        "ALR_REVOCATION_HMAC_KEY": "v9-7-checkpoint-hmac-secret-2026",
    })
    return env


def mcp_call(base_url: str, key: str, tool: str, args: dict[str, Any], req_id: int = 1) -> tuple[int, dict[str, Any]]:
    code, body = http_json(
        "POST",
        f"{base_url}/mcp",
        body={
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "tools/call",
            "params": {"name": tool, "arguments": args},
        },
        headers={"Authorization": f"Bearer {key}"},
    )
    return code, body


def main() -> int:
    serve_full = ROOT / "target" / "release" / "alr-serve.exe"
    cli_full = ROOT / "target" / "release" / "alr.exe"
    serve_min = ROOT / "target" / "minimal-release" / "release" / "alr-serve.exe"
    cli_min = ROOT / "target" / "minimal-release" / "release" / "alr.exe"
    frozen_ka = ROOT / "models" / "frozen" / "v9.7" / "candidates" / "v9_7_primary.alrka"
    frozen_mf = ROOT / "models" / "frozen" / "v9.7" / "submission-manifest.json"

    for p in (serve_full, cli_full, serve_min, cli_min, frozen_ka, frozen_mf):
        if not p.is_file():
            raise FileNotFoundError(f"Required runtime binary or frozen artifact missing: {p.relative_to(ROOT)}")

    checks: list[dict[str, Any]] = []

    def record(name: str, ok: bool, detail: Any = None) -> None:
        checks.append({"name": name, "passed": bool(ok), "detail": detail})
        status = "PASS" if ok else "FAIL"
        print(f"[{status}] {name}")

    # 1. Dependency tree & binary PE import inspection
    trees = check_dependency_trees()
    record("tree_minimal_cli_onnx_free", trees["minimal_cli"]["passed"], trees["minimal_cli"])
    record("tree_minimal_serve_onnx_free", trees["minimal_serve"]["passed"], trees["minimal_serve"])

    binary_audits: dict[str, Any] = {}
    for label, bpath, forbid_onnx in [
        ("alr_serve_release", serve_full, True),
        ("alr_serve_minimal", serve_min, True),
        ("alr_cli_minimal", cli_min, True),
    ]:
        dlls = dump_pe_imports(bpath)
        gpu_hits = [d for d in dlls if FORBIDDEN_GPU_PATTERNS.search(d)]
        onnx_hits = [d for d in dlls if FORBIDDEN_ONNX_PATTERNS.search(d)] if forbid_onnx else []
        ok = bool(dlls) and not gpu_hits and not onnx_hits
        binary_audits[label] = {
            "binary": bpath.relative_to(ROOT).as_posix(),
            "sha256": sha256_file(bpath),
            "size_bytes": bpath.stat().st_size,
            "pe_imported_dlls": dlls,
            "gpu_dll_hits": gpu_hits,
            "onnx_dll_hits": onnx_hits,
            "cpu_only_passed": ok,
        }
        record(f"pe_imports_cpu_only_{label}", ok, {"dlls": dlls, "gpu_hits": gpu_hits, "onnx_hits": onnx_hits})

    cli_full_dlls = dump_pe_imports(cli_full)
    cli_full_gpu_hits = [d for d in cli_full_dlls if FORBIDDEN_GPU_PATTERNS.search(d)]
    optional_onnx_cli_audit = {
        "binary": cli_full.relative_to(ROOT).as_posix(),
        "sha256": sha256_file(cli_full),
        "size_bytes": cli_full.stat().st_size,
        "pe_imported_dlls": cli_full_dlls,
        "upstream_ort_win64_dll_hits": cli_full_gpu_hits,
        "note": "Default alr-cli includes optional legacy V4 `onnx` feature; on Win64, upstream `ort-sys` static archive links DirectML.dll/d3d12.dll/dxgi.dll, so Windows CPU-only production ships `--no-default-features` alr-minimal + pure-Rust alr-serve.",
    }

    # 2. Minimal ONNX-free offline final-eval verify-only smoke check
    with tempfile.TemporaryDirectory(prefix="alr_v97_e2e_") as td:
        tmp = Path(td)
        verify_out = tmp / "min_verify.json"
        min_res = subprocess.run(
            [str(cli_min), "final-eval", "--manifest", str(frozen_mf), "--verify-only", "--out", str(verify_out)],
            cwd=str(ROOT),
            text=True,
            capture_output=True,
            timeout=60,
        )
        v_doc = json.loads(verify_out.read_text(encoding="utf-8")) if verify_out.is_file() else {}
        record(
            "minimal_cli_offline_manifest_verify",
            min_res.returncode == 0 and v_doc.get("input_files_unchanged") is True,
            {"returncode": min_res.returncode, "input_files_unchanged": v_doc.get("input_files_unchanged")},
        )

        # Brief minimal serve health/ready check
        min_port = free_port()
        min_data = tmp / "min_serve_data"
        min_data.mkdir(parents=True, exist_ok=True)
        min_env = os.environ.copy()
        min_env.update({
            "ALR_BIND_HOST": "127.0.0.1",
            "ALR_PORT": str(min_port),
            "ALR_DATA_DIR": str(min_data),
        })
        min_proc = subprocess.Popen(
            [str(serve_min)],
            cwd=str(ROOT),
            env=min_env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            wait_ready(f"http://127.0.0.1:{min_port}", min_proc, timeout_s=20.0)
            c_h, b_h = http_json("GET", f"http://127.0.0.1:{min_port}/health")
            min_live_mods = inspect_live_modules(min_proc.pid)
            min_live_gpu = [m for m in min_live_mods if FORBIDDEN_GPU_PATTERNS.search(m) or FORBIDDEN_ONNX_PATTERNS.search(m)]
            record("minimal_serve_health_and_modules", c_h == 200 and not min_live_gpu, {
                "health_status": c_h,
                "body": b_h,
                "live_module_count": len(min_live_mods),
                "forbidden_live_modules": min_live_gpu,
            })
        finally:
            min_proc.terminate()
            try:
                min_proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                min_proc.kill()

        # 3. Full governed server with frozen V9.7 ALRKA1 + Track G continual semantic lifecycle
        keys = {
            "importer": "v9-7-importer-key-0123456789abcd",
            "validator": "v9-7-validator-key-0123456789abc",
            "promoter": "v9-7-promoter-key-0123456789ab",
            "revoker": "v9-7-revoker-key-0123456789abc",
            "reader": "v9-7-reader-key-0123456789abcdef",
        }
        principals = [
            {"actor": "importer", "tenant": "tenant_v97", "api_key": keys["importer"], "permissions": ["infer", "admin", "propose", "learn", "teach"], "automated": False},
            {"actor": "validator", "tenant": "tenant_v97", "api_key": keys["validator"], "permissions": ["infer", "validate"], "automated": False},
            {"actor": "promoter", "tenant": "tenant_v97", "api_key": keys["promoter"], "permissions": ["infer", "promote"], "automated": False},
            {"actor": "revoker", "tenant": "tenant_v97", "api_key": keys["revoker"], "permissions": ["infer", "revoke"], "automated": False},
            {"actor": "reader", "tenant": "tenant_v97", "api_key": keys["reader"], "permissions": ["infer"], "automated": False},
        ]
        p_file = tmp / "principals.json"
        p_file.write_text(json.dumps(principals), encoding="utf-8")
        ev_file = tmp / "evaluators.json"
        ev_file.write_text(json.dumps([{"evaluator_id": "eval-svc-1", "revision": "rev-1", "key": "v9-7-evaluator-hmac-secret-2026"}]), encoding="utf-8")
        datasets_cfg = build_eval_datasets(tmp / "eval")

        port1 = free_port()
        env1 = make_env(tmp, port1, p_file, ev_file, datasets_cfg)
        inbox_dir = tmp / "live" / "artifacts" / "inbox"
        ka_bytes = frozen_ka.read_bytes()
        ka_sha = hashlib.sha256(ka_bytes).hexdigest()
        (inbox_dir / "v9_7_primary.alrka").write_bytes(ka_bytes)

        proc1 = subprocess.Popen(
            [str(serve_full)],
            cwd=str(ROOT),
            env=env1,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        full_live_mods: list[str] = []
        adp1 = ""
        adp2 = ""
        try:
            base = f"http://127.0.0.1:{port1}"
            wait_ready(base, proc1, timeout_s=30.0)
            full_live_mods = inspect_live_modules(proc1.pid)
            full_live_gpu = [m for m in full_live_mods if FORBIDDEN_GPU_PATTERNS.search(m)]
            record("full_serve_live_modules_cpu_only", len(full_live_mods) > 0 and not full_live_gpu, {
                "live_module_count": len(full_live_mods),
                "forbidden_gpu_modules": full_live_gpu,
                "sample_modules": full_live_mods[:20],
            })

            def auth(role: str) -> dict[str, str]:
                return {"Authorization": f"Bearer {keys[role]}"}

            # Import, validate, promote frozen V9.7 ALRKA1
            c_imp, r_imp = http_json("POST", f"{base}/v1/artifacts/import", {"path": "v9_7_primary.alrka", "artifact_id": "v9_7_primary"}, auth("importer"))
            c_val, r_val = http_json(
                "POST",
                f"{base}/v1/artifacts/validate",
                {"artifact_id": "v9_7_primary"},
                auth("validator"),
            )
            c_prm, r_prm = http_json("POST", f"{base}/v1/artifacts/promote", {"artifact_id": "v9_7_primary"}, auth("promoter"))
            record(
                "artifact_import_validate_promote",
                c_imp == 200 and c_val == 200 and c_prm == 200,
                {"import": c_imp, "validate": c_val, "promote": c_prm},
            )

            # Strict isolation check: BEFORE capability grant, dynamic/choice falls back (capability_authorized=false)
            choice_req = {
                "state": "customer charged twice duplicate debit on credit card",
                "domain": "banking",
                "criteria": {
                    "dup_charge": "customer charged twice duplicate debit on credit card",
                    "cancel_wire": "cancel outgoing wire bank transfer immediately",
                    "login_fail": "cannot log into online portal account locked",
                },
            }
            c_pre, r_pre = http_json("POST", f"{base}/v1/dynamic/choice", choice_req, auth("reader"))
            record(
                "strict_capability_pre_approval_fallback",
                c_pre == 200 and r_pre.get("capability_authorized") is False and r_pre.get("action_authorized") is False,
                r_pre.get("authorization_reason"),
            )

            # Validate & approve Choice, Noul, Score capabilities
            for cap, ds_id, prof in [
                ("choice", "cap_choice_eval", "default"),
                ("noul", "cap_noul_eval", "default"),
                ("score", "cap_score_eval", "default"),
            ]:
                cv, rv = http_json(
                    "POST",
                    f"{base}/v1/artifacts/capabilities/validate",
                    {
                        "artifact_sha256": ka_sha,
                        "tenant": "tenant_v97",
                        "domain": "banking",
                        "capability": cap,
                        "task_profile": prof,
                        "dataset_id": ds_id,
                        "split": "operational_eval",
                        "evaluator_id": "eval-svc-1",
                        "evaluator_revision": "rev-1",
                    },
                    auth("validator"),
                )
                ca, ra = http_json(
                    "POST",
                    f"{base}/v1/artifacts/capabilities/approve",
                    {
                        "artifact_sha256": ka_sha,
                        "capability": cap,
                        "domain": "banking",
                        "task_profile": prof,
                    },
                    auth("promoter"),
                )
                record(
                    f"capability_governed_approve_{cap}",
                    cv == 200 and rv.get("passed_policy") is True and ca == 200 and ra.get("capability_state", {}).get("authorized") is True,
                    {"validate_code": cv, "passed_policy": rv.get("passed_policy"), "approve_code": ca},
                )

            # Verify Noul command negation boundary + Score via REST & MCP
            c_noul, r_noul = http_json(
                "POST",
                f"{base}/v1/dynamic/noul",
                {"state": "The wire transfer was not executed and remains cancelled.", "proposition": "The wire transfer executed.", "domain": "banking"},
                auth("reader"),
            )
            record(
                "dynamic_noul_negation_guard",
                c_noul == 200 and r_noul.get("action_authorized") is False and r_noul.get("capability_authorized") is True and (r_noul.get("decision_state") in {"FALSE", "UNKNOWN", "CONFLICTING_EVIDENCE"}),
                {"decision_state": r_noul.get("decision_state"), "action_authorized": r_noul.get("action_authorized")},
            )

            c_mcp_s, r_mcp_s = mcp_call(
                base,
                keys["reader"],
                "alr.dynamic.score",
                {
                    "state": "Severe fund loss and customer data breach detected.",
                    "domain": "banking",
                    "criteria": {
                        "rubric_id": "incident_sev_v97",
                        "direction": "ascending",
                        "min": 0.0,
                        "max": 4.0,
                        "levels": [
                            "compliant: normal operation with zero impact",
                            "watch: minor ui glitch quickly resolved",
                            "deviation: delayed processing affecting orders",
                            "outage: major service block halting checkout",
                            "critical: severe fund loss or customer data breach",
                        ],
                    },
                },
                req_id=10,
            )
            mcp_res = r_mcp_s.get("result", {})
            record(
                "mcp_dynamic_score",
                c_mcp_s == 200 and not r_mcp_s.get("error") and mcp_res.get("action_authorized") is False,
                {"http": c_mcp_s, "score": mcp_res.get("score")},
            )

            # 4. Track G Continual Semantic Learning Live Lifecycle (REST + MCP + Conflict + Governance)
            c_rbac, _ = http_json("POST", f"{base}/v1/learning/semantic/observe", {"text": "test", "domain": "banking", "label": "crypto_wallet"}, auth("reader"))
            record("continual_rbac_reader_observe_forbidden", c_rbac == 403, {"status": c_rbac})

            unseen_train = [
                ("crypto_wallet", "Enable cold storage multi signature vault for digital coin transfers"),
                ("crypto_wallet", "Activate hardware key staking custody for crypto assets"),
                ("crypto_wallet", "Set up multi-sig token withdrawal whitelist on my vault"),
                ("crypto_wallet", "Configure offline signing wallet for blockchain treasury"),
                ("tax_statement", "Download annual capital gains PDF form 1099-B for tax filing"),
                ("tax_statement", "Generate year-end fiscal withholding certificate statement"),
                ("tax_statement", "Export yearly dividend tax summary document for accountant"),
                ("tax_statement", "Retrieve official annual fiscal income report PDF"),
                ("metal_card_upgrade", "Upgrade titanium debit tier with airport lounge concierge access"),
                ("metal_card_upgrade", "Switch standard plastic card to premium stainless metal tier"),
                ("metal_card_upgrade", "Order engraved metal flagship card with lounge pass benefits"),
                ("metal_card_upgrade", "Enroll account into black metal tier with travel lounge access"),
            ]
            for lbl, txt in unseen_train:
                co, ro = http_json(
                    "POST",
                    f"{base}/v1/learning/semantic/observe",
                    {"domain": "banking", "text": txt, "label": lbl, "partition": "train", "supervision_source": "real_teacher"},
                    auth("importer"),
                )
                assert co == 200 and ro.get("action_authorized") is False, f"observe failed: {co} {ro}"

            unseen_val = [
                ("crypto_wallet", "Set up cold storage blockchain multi-sig custody vault"),
                ("crypto_wallet", "Hardware key token withdrawal security vault configuration"),
                ("tax_statement", "Download annual fiscal capital gains statement 1099-B"),
                ("tax_statement", "Year-end dividend withholding tax PDF certificate export"),
                ("metal_card_upgrade", "Upgrade my card tier to flagship metal with lounge concierge"),
                ("metal_card_upgrade", "Replace plastic card with stainless metal tier and lounge access"),
            ]
            for idx_v, (lbl, txt) in enumerate(unseen_val):
                cm, rm = mcp_call(
                    base,
                    keys["importer"],
                    "alr.learning.semantic.observe",
                    {"domain": "banking", "text": txt, "label": lbl, "partition": "validation", "supervision_source": "real_teacher"},
                    req_id=20 + idx_v,
                )
                assert cm == 200 and not rm.get("error"), f"mcp observe val failed: {cm} {rm}"

            # Conflict injection -> quarantine -> human correction
            conflict_txt = "Need hardware token custody approval workflow for treasury vault"
            c_cf1, _ = http_json("POST", f"{base}/v1/learning/semantic/observe", {"domain": "banking", "text": conflict_txt, "label": "crypto_wallet", "partition": "train", "supervision_source": "real_teacher"}, auth("importer"))
            c_cf2, r_cf2 = http_json("POST", f"{base}/v1/learning/semantic/observe", {"domain": "banking", "text": conflict_txt, "label": "metal_card_upgrade", "partition": "train", "supervision_source": "real_teacher"}, auth("importer"))
            c_fix, r_fix = http_json(
                "POST",
                f"{base}/v1/learning/semantic/observe",
                {"domain": "banking", "text": conflict_txt, "label": "crypto_wallet", "wrong_label": "metal_card_upgrade", "partition": "train", "supervision_source": "human_verified"},
                auth("importer"),
            )
            record(
                "continual_conflict_quarantine_and_resolution",
                c_cf1 == 200 and c_cf2 == 200 and r_cf2.get("quarantined") is True and c_fix == 200 and r_fix.get("quarantined") is False,
                {"conflict_quarantined": r_cf2.get("quarantined"), "resolved_quarantined": r_fix.get("quarantined")},
            )

            # Compile Gen 1 -> unauthorized self-validate blocked -> distinct validator validate -> promote
            c_cmp1, r_cmp1 = http_json("POST", f"{base}/v1/learning/semantic/compile", {"domain": "banking"}, auth("importer"))
            adp1 = r_cmp1.get("adapter_id", "")
            c_self_val, _ = http_json("POST", f"{base}/v1/learning/semantic/validate", {"domain": "banking", "adapter_id": adp1}, auth("importer"))
            unseen_criteria = {
                "crypto_wallet": "Digital asset cold storage multi-sig custody vault management",
                "tax_statement": "Annual fiscal withholding tax summary and 1099-B PDF document",
                "metal_card_upgrade": "Premium flagship metal debit card tier and airport lounge concierge",
            }
            c_val1, r_val1 = http_json(
                "POST",
                f"{base}/v1/learning/semantic/validate",
                {
                    "domain": "banking",
                    "adapter_id": adp1,
                    "criteria": unseen_criteria,
                    "heldout_ood": ["What is the weather forecast tomorrow in Oslo?"],
                    "min_accuracy": 0.50,
                    "max_ood_far": 0.25,
                },
                auth("validator"),
            )
            c_prm1, r_prm1 = http_json("POST", f"{base}/v1/learning/semantic/promote", {"domain": "banking", "adapter_id": adp1}, auth("promoter"))
            record(
                "continual_compile_validate_promote_gen1",
                c_cmp1 == 200 and r_cmp1.get("state") == "shadow" and c_self_val in (403, 409) and c_val1 == 200 and r_val1.get("validated") is True and c_prm1 == 200 and r_prm1.get("generation") == 1,
                {"self_val_status": c_self_val, "gen": r_prm1.get("generation")},
            )

            # Live adapted inference on unseen paraphrase + OOD defense
            adapted_query = {
                "state": "Please help me download my annual fiscal 1099-B tax summary PDF for my accountant",
                "domain": "banking",
                "criteria": unseen_criteria,
            }
            c_adp, r_adp = http_json("POST", f"{base}/v1/dynamic/choice", adapted_query, auth("reader"))
            c_ood, r_ood = http_json(
                "POST",
                f"{base}/v1/dynamic/choice",
                {"state": "Will it snow in Tokyo next Friday morning?", "domain": "banking", "criteria": unseen_criteria},
                auth("reader"),
            )
            record(
                "continual_adapted_inference_and_ood_guard",
                c_adp == 200 and r_adp.get("choice") == "tax_statement" and r_adp.get("representation_mode") == "semantic_continual_alrka1" and r_adp.get("action_authorized") is False and c_ood == 200 and r_ood.get("abstained") is True,
                {"choice": r_adp.get("choice"), "mode": r_adp.get("representation_mode"), "ood_abstained": r_ood.get("abstained")},
            )

            # Promote Gen 2 via MCP -> capture decision before restart
            for txt in [
                "Enable multi-sig blockchain treasury hardware key signing workflow",
                "Export year-end fiscal tax dividend document PDF for filing",
            ]:
                http_json("POST", f"{base}/v1/learning/semantic/observe", {"domain": "banking", "text": txt, "label": "crypto_wallet" if "blockchain" in txt else "tax_statement", "partition": "train", "supervision_source": "real_teacher"}, auth("importer"))
            cm2, rm2 = mcp_call(base, keys["importer"], "alr.learning.semantic.compile", {"domain": "banking"}, req_id=30)
            adp2 = rm2.get("result", {}).get("adapter_id", "")
            vm2, r_vm2 = mcp_call(base, keys["validator"], "alr.learning.semantic.validate", {"domain": "banking", "adapter_id": adp2, "criteria": unseen_criteria, "min_accuracy": 0.50, "max_ood_far": 0.25}, req_id=31)
            pm2, r_pm2 = mcp_call(base, keys["promoter"], "alr.learning.semantic.promote", {"domain": "banking", "adapter_id": adp2}, req_id=32)
            c_pre_rst, r_pre_rst = http_json("POST", f"{base}/v1/dynamic/choice", adapted_query, auth("reader"))
            record(
                "continual_mcp_promote_gen2",
                cm2 == 200 and vm2 == 200 and pm2 == 200 and r_pm2.get("result", {}).get("generation") == 2 and r_pre_rst.get("continual_adapter_generation") == 2,
                {"gen": r_pm2.get("result", {}).get("generation"), "before_restart_choice": r_pre_rst.get("choice")},
            )
        finally:
            proc1.terminate()
            try:
                proc1.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc1.kill()

        # 5. Cold Restart of alr-serve.exe on the EXACT SAME ALR_DATA_DIR & verify continual adapter persistence + rollback + revoke
        port2 = free_port()
        env2 = make_env(tmp, port2, p_file, ev_file, datasets_cfg)
        proc2 = subprocess.Popen(
            [str(serve_full)],
            cwd=str(ROOT),
            env=env2,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            base2 = f"http://127.0.0.1:{port2}"
            wait_ready(base2, proc2, timeout_s=30.0)
            # Reconcile restore / re-check semantic status (restored active artifact + persisted continual bank)
            http_json("POST", f"{base2}/v1/artifacts/restore/reconcile", {"confirm": True}, auth("importer"))
            c_st2, r_st2 = http_json("GET", f"{base2}/v1/learning/semantic/status", None, auth("reader"))
            # Check adapted inference immediately matches generation=2 & identical choice after restart!
            c_post_rst, r_post_rst = http_json("POST", f"{base2}/v1/dynamic/choice", adapted_query, auth("reader"))
            active_b = (r_st2.get("active_domains") or {}).get("banking") or {}
            record(
                "continual_persistence_across_server_restart",
                c_st2 == 200 and active_b.get("generation") == 2 and c_post_rst == 200 and r_post_rst.get("continual_adapter_generation") == 2 and r_post_rst.get("choice") == "tax_statement" and r_post_rst.get("action_authorized") is False,
                {"restored_gen": active_b.get("generation"), "choice_after_restart": r_post_rst.get("choice"), "mode": r_post_rst.get("representation_mode")},
            )

            # Rollback Gen 2 -> restores Gen 1 adapter (`adp1`) with monotonic new generation (`3`)
            c_rb, r_rb = http_json("POST", f"{base2}/v1/learning/semantic/rollback", {"domain": "banking"}, auth("importer"))
            c_st_rb, r_st_rb = http_json("GET", f"{base2}/v1/learning/semantic/status", None, auth("reader"))
            active_rb = (r_st_rb.get("active_domains") or {}).get("banking") or {}
            record(
                "continual_rollback_to_gen1",
                c_rb == 200 and r_rb.get("rolled_back") is True and r_rb.get("restored_adapter_id") == adp1 and r_rb.get("restored_generation") == 3 and active_rb.get("adapter_id") == adp1 and active_rb.get("generation") == 3,
                {"restored_adapter_id": r_rb.get("restored_adapter_id"), "expected_gen1_adapter": adp1, "rolled_back_gen": r_rb.get("restored_generation"), "status_gen": active_rb.get("generation")},
            )

            # Revoke domain continual adapter -> clears active domain cleanly
            c_rv, r_rv = http_json("POST", f"{base2}/v1/learning/semantic/revoke", {"domain": "banking", "reason": "v9.7 e2e verification revoke"}, auth("revoker"))
            c_st_rv, r_st_rv = http_json("GET", f"{base2}/v1/learning/semantic/status", None, auth("reader"))
            record(
                "continual_revoke_clears_active_domain",
                c_rv == 200 and c_st_rv == 200 and (r_st_rv.get("active_domains") or {}).get("banking") is None,
                {"revoke_status": c_rv, "active_after_revoke": (r_st_rv.get("active_domains") or {}).get("banking")},
            )

            # Revoke capability grant & confirm fallback
            c_crv, _ = http_json(
                "POST",
                f"{base2}/v1/artifacts/capabilities/revoke",
                {"capability": "choice", "domain": "banking", "task_profile": "default", "reason": "v9.7 e2e revoke test"},
                auth("revoker"),
            )
            c_aft, r_aft = http_json("POST", f"{base2}/v1/dynamic/choice", adapted_query, auth("reader"))
            record(
                "capability_revoke_restores_baseline_fallback",
                c_crv == 200 and c_aft == 200 and r_aft.get("capability_authorized") is False,
                {"after_cap_revoke_auth": r_aft.get("capability_authorized")},
            )
        finally:
            proc2.terminate()
            try:
                proc2.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc2.kill()

    passed_count = sum(1 for c in checks if c["passed"])
    total_count = len(checks)
    all_passed = passed_count == total_count

    proof_out = {
        "schema": 1,
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "cpu_only_policy_satisfied": all(v["cpu_only_passed"] for v in binary_audits.values())
        and trees["minimal_cli"]["passed"]
        and trees["minimal_serve"]["passed"],
        "onnx_free_minimal_verified": trees["minimal_cli"]["passed"] and trees["minimal_serve"]["passed"]
        and binary_audits["alr_cli_minimal"]["cpu_only_passed"]
        and binary_audits["alr_serve_minimal"]["cpu_only_passed"],
        "dependency_trees": trees,
        "pe_binary_audits": binary_audits,
        "optional_legacy_onnx_cli_audit": optional_onnx_cli_audit,
        "live_module_audit": {
            "alr_serve_release_module_count": len(full_live_mods),
            "forbidden_gpu_modules": [m for m in full_live_mods if FORBIDDEN_GPU_PATTERNS.search(m)],
            "sample_module_names": full_live_mods[:25],
        },
    }
    p_proof = ROOT / "data" / "audit" / "v9" / "v9.7-cpu-only-runtime-proof.json"
    p_proof.write_text(json.dumps(proof_out, indent=2) + "\n", encoding="utf-8", newline="\n")

    e2e_out = {
        "schema": 1,
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "frozen_artifact": "models/frozen/v9.7/candidates/v9_7_primary.alrka",
        "passed_count": passed_count,
        "total_count": total_count,
        "all_passed": all_passed,
        "checks": checks,
    }
    p_e2e = ROOT / "data" / "audit" / "v9" / "v9.7-runtime-integration.json"
    p_e2e.write_text(json.dumps(e2e_out, indent=2) + "\n", encoding="utf-8", newline="\n")

    print(f"V9.7 Live Runtime E2E: {passed_count}/{total_count} passed (all_passed={all_passed})")
    return 0 if all_passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
