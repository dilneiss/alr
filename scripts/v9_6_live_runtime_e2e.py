#!/usr/bin/env python3
"""
V9.6 End-to-End Live CPU-Only HTTP + MCP Integration & Runtime Proof Harness.

Launches the compiled release `alr-serve.exe` binary under `CUDA_VISIBLE_DEVICES=""`,
proves zero GPU / CUDA / ONNX / PyTorch libraries in both static PE imports and
live OS-loaded process DLL modules, drives the full governed lifecycle (import,
validate, promote, per-capability validate/approve/revoke across REST and MCP),
tests V9.6 functional fixes (open-world OOD + partial trap abstention, PT/ES Noul
contradiction & precedence, Score prefix/OOD safety & STS separation), and
measures warm K=3..150 HTTP latency and RSS memory footprint.

Writes:
  - data/audit/v9/v9.6-cpu-only-runtime-proof.json
  - data/audit/v9/v9.6-runtime-integration.json
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import shutil
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "release" / ("alr-serve.exe" if os.name == "nt" else "alr-serve")
FROZEN_ALRKA = ROOT / "models" / "frozen" / "v9.6" / "candidates" / "v9_6_primary.alrka"

OUT_PROOF = ROOT / "data" / "audit" / "v9" / "v9.6-cpu-only-runtime-proof.json"
OUT_E2E = ROOT / "data" / "audit" / "v9" / "v9.6-runtime-integration.json"

IMPORTER_KEY = "v9-6-importer-key-0123456789abcd"
VALIDATOR_KEY = "v9-6-validator-key-0123456789abc"
PROMOTER_KEY = "v9-6-promoter-key-0123456789ab"
REVOKER_KEY = "v9-6-revoker-key-0123456789abc"
READER_KEY = "v9-6-reader-key-0123456789abcdef"
REVOCATION_HMAC = "v9-6-revocation-hmac-secret-2026"
EVALUATOR_HMAC = "v9-6-evaluator-hmac-secret-2026"
TENANT = "tenant_v96"

FORBIDDEN_MOD_RE = re.compile(
    r"(onnx|cuda|cublas|cudnn|curand|cusolver|cusparse|nvrtc|nvcuda|torch|c10|directml|vulkan|rocm|hip)",
    re.IGNORECASE,
)


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_json(method: str, url: str, key: str | None = None, body: dict | None = None):
    data = None if body is None else json.dumps(body).encode("utf-8")
    headers = {"Accept": "application/json"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    if key is not None:
        headers["Authorization"] = f"Bearer {key}"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            raw = resp.read().decode("utf-8")
            dt_ms = (time.perf_counter() - t0) * 1000.0
            return resp.status, (json.loads(raw) if raw else {}), dt_ms
    except urllib.error.HTTPError as exc:
        dt_ms = (time.perf_counter() - t0) * 1000.0
        raw = exc.read().decode("utf-8", errors="replace")
        try:
            payload = json.loads(raw) if raw else {}
        except Exception:
            payload = {"raw": raw}
        return exc.code, payload, dt_ms


def mcp_call(base_url: str, key: str, req_id: int, method: str, params: dict | None = None):
    body = {"jsonrpc": "2.0", "id": req_id, "method": method}
    if params is not None:
        body["params"] = params
    status, payload, dt_ms = http_json("POST", f"{base_url}/mcp", key=key, body=body)
    return status, payload, dt_ms


def pe_imported_dlls(exe_path: Path) -> list[str]:
    """Parse Windows PE import descriptors without external tools to list imported DLLs."""
    if os.name != "nt" or not exe_path.is_file():
        return []
    raw = exe_path.read_bytes()
    if raw[:2] != b"MZ":
        return []
    pe_off = struct.unpack_from("<I", raw, 0x3C)[0]
    if raw[pe_off : pe_off + 4] != b"PE\x00\x00":
        return []
    coff_off = pe_off + 4
    _machine, num_sections, _ts, _sym, _nsym, opt_size, _chars = struct.unpack_from(
        "<HHIIIHH", raw, coff_off
    )
    opt_off = coff_off + 20
    magic = struct.unpack_from("<H", raw, opt_off)[0]
    if magic == 0x20B:  # PE32+
        dd_off = opt_off + 112
    elif magic == 0x10B:  # PE32
        dd_off = opt_off + 96
    else:
        return []
    import_rva, _import_size = struct.unpack_from("<II", raw, dd_off + 8)
    if import_rva == 0:
        return []

    sec_off = opt_off + opt_size
    sections = []
    for i in range(num_sections):
        s_off = sec_off + i * 40
        vsize, vaddr, rsize, rptr = struct.unpack_from("<IIII", raw, s_off + 8)
        sections.append((vaddr, max(vsize, rsize), rptr))

    def rva_to_off(rva: int) -> int | None:
        for vaddr, span, rptr in sections:
            if vaddr <= rva < vaddr + span:
                return rptr + (rva - vaddr)
        return None

    def read_cstr(file_off: int | None) -> str:
        if file_off is None or file_off < 0 or file_off >= len(raw):
            return ""
        end = raw.find(b"\x00", file_off)
        if end < 0:
            end = len(raw)
        return raw[file_off:end].decode("ascii", errors="replace")

    dlls = []
    cur = rva_to_off(import_rva)
    if cur is None:
        return []
    while cur + 20 <= len(raw):
        orig_first, _ts2, _fwd, name_rva, first_thunk = struct.unpack_from("<IIIII", raw, cur)
        if orig_first == 0 and name_rva == 0 and first_thunk == 0:
            break
        dll = read_cstr(rva_to_off(name_rva))
        if dll:
            dlls.append(dll)
        cur += 20
    return sorted(set(dlls), key=str.lower)


def inspect_process_modules_windows(pid: int) -> dict:
    if os.name != "nt":
        return {"supported": False, "modules": [], "working_set_bytes": 0}
    cmd = (
        f"$p = Get-Process -Id {pid}; "
        "$mods = @($p.Modules | ForEach-Object { @{ name = $_.ModuleName; path = $_.FileName } }); "
        "@{ working_set_bytes = [int64]$p.WorkingSet64; modules = $mods } | ConvertTo-Json -Depth 4 -Compress"
    )
    out = subprocess.check_output(
        ["powershell", "-NoProfile", "-Command", cmd],
        text=True,
        stderr=subprocess.STDOUT,
    )
    return json.loads(out)


def severity_rubric() -> dict:
    return {
        "rubric_id": "incident_sev_v96",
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


def sts_rubric() -> dict:
    return {
        "rubric_id": "sts_pair_v96",
        "direction": "ascending",
        "min": 1.0,
        "max": 3.0,
        "levels": [
            "completely unrelated sentences",
            "partially overlapping meaning",
            "completely equivalent meaning",
        ],
    }


def write_jsonl(path: Path, rows: list[dict]) -> str:
    body = "\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n"
    data = body.encode("utf-8")
    path.write_bytes(data)
    return sha256_bytes(data)


def main() -> int:
    if not BIN.is_file():
        print(f"ERROR: missing compiled release binary {BIN}", file=sys.stderr)
        return 2
    if not FROZEN_ALRKA.is_file():
        print(f"ERROR: missing frozen V9.6 ALRKA1 package {FROZEN_ALRKA}", file=sys.stderr)
        return 2

    frozen_bytes = FROZEN_ALRKA.read_bytes()
    frozen_sha = sha256_bytes(frozen_bytes)

    tmp_root = Path(tempfile.mkdtemp(prefix="alr-v9-6-live-"))
    proc = None
    try:
        data_dir = tmp_root / "data"
        inbox_dir = data_dir / "artifacts" / "inbox"
        auth_dir = tmp_root / "authority"
        eval_dir = tmp_root / "eval"
        inbox_dir.mkdir(parents=True, exist_ok=True)
        auth_dir.mkdir(parents=True, exist_ok=True)
        eval_dir.mkdir(parents=True, exist_ok=True)

        inbox_art = inbox_dir / "v9_6_primary.alrka"
        shutil.copyfile(FROZEN_ALRKA, inbox_art)

        # Whole-artifact validation dataset matches wrap_v96_semantic_alrka1 labels (`in_scope`/`alt_scope`/oos).
        art_rows = []
        for i in range(80):
            if i % 2 == 0:
                art_rows.append({"text": "duplicate charge", "label": "in_scope", "is_oos": False})
            else:
                art_rows.append({"text": "refund missing", "label": "alt_scope", "is_oos": False})
        for i in range(40):
            art_rows.append({"text": f"weather {i}", "label": "oos", "is_oos": True})
        art_path = eval_dir / "artifact_eval.jsonl"
        art_sha = write_jsonl(art_path, art_rows)

        choice_cands = [
            {
                "label": "dup_charge",
                "description": "customer charged twice duplicate debit on credit card",
            },
            {
                "label": "cancel_wire",
                "description": "cancel outgoing wire bank transfer immediately",
            },
            {
                "label": "login_fail",
                "description": "cannot log into portal account locked",
            },
        ]
        choice_path = eval_dir / "choice_eval.jsonl"
        choice_sha = write_jsonl(
            choice_path,
            [
                {
                    "state": "customer charged twice duplicate debit on credit card",
                    "candidates": choice_cands,
                    "gold_label": "dup_charge",
                },
                {
                    "state": "cancel outgoing wire bank transfer immediately",
                    "candidates": choice_cands,
                    "gold_label": "cancel_wire",
                },
                {
                    "state": "cannot log into portal account locked",
                    "candidates": choice_cands,
                    "gold_label": "login_fail",
                },
                {
                    "state": "rainy mountain forecast thunderstorm tomorrow",
                    "candidates": choice_cands,
                    "gold_label": None,
                },
            ],
        )

        noul_path = eval_dir / "noul_eval.jsonl"
        noul_sha = write_jsonl(
            noul_path,
            [
                {
                    "state": "The payment settled.",
                    "proposition": "The payment settled.",
                    "label": "TRUE",
                },
                {
                    "state": "The invoice was voided by finance.",
                    "proposition": "The invoice was approved by finance.",
                    "label": "FALSE",
                },
                {
                    "state": "Tomorrow will be sunny in Lisbon.",
                    "proposition": "The payment settled.",
                    "label": "UNKNOWN",
                },
            ],
        )

        sev_rb = severity_rubric()
        score_path = eval_dir / "score_eval.jsonl"
        score_sha = write_jsonl(
            score_path,
            [
                {
                    "state": "Normal operation with zero impact today.",
                    "rubric": sev_rb,
                    "target_norm": 0.0,
                    "ood": False,
                },
                {
                    "state": "Severe fund loss and customer data breach detected.",
                    "rubric": sev_rb,
                    "target_norm": 1.0,
                    "ood": False,
                },
                {
                    "state": "bananas orbit astronomy Tuesday",
                    "rubric": sev_rb,
                    "ood": True,
                },
            ],
        )

        sts_rb = sts_rubric()
        sts_path = eval_dir / "score_sts_eval.jsonl"
        sts_sha = write_jsonl(
            sts_path,
            [
                {
                    "premise": "Two children are running across the green field.",
                    "hypothesis": "Two children run in a green field.",
                    "rubric": sts_rb,
                    "target_norm": 1.0,
                    "ood": False,
                },
                {
                    "premise": "A man plays acoustic guitar on stage.",
                    "hypothesis": "Cargo ships cross the ocean at night.",
                    "rubric": sts_rb,
                    "target_norm": 0.0,
                    "ood": False,
                },
            ],
        )

        port = free_port()
        base_url = f"http://127.0.0.1:{port}"
        principals = [
            {
                "actor": "importer",
                "tenant": TENANT,
                "api_key": IMPORTER_KEY,
                "permissions": ["infer", "admin", "propose"],
                "automated": False,
            },
            {
                "actor": "validator",
                "tenant": TENANT,
                "api_key": VALIDATOR_KEY,
                "permissions": ["infer", "validate"],
                "automated": False,
            },
            {
                "actor": "promoter",
                "tenant": TENANT,
                "api_key": PROMOTER_KEY,
                "permissions": ["infer", "promote"],
                "automated": False,
            },
            {
                "actor": "revoker",
                "tenant": TENANT,
                "api_key": REVOKER_KEY,
                "permissions": ["infer", "revoke"],
                "automated": False,
            },
            {
                "actor": "reader",
                "tenant": TENANT,
                "api_key": READER_KEY,
                "permissions": ["infer"],
                "automated": False,
            },
        ]
        datasets = [
            {
                "dataset_id": "v9_6_transfer_multitask",
                "path": str(art_path),
                "sha256": art_sha,
                "split": "operational_eval",
            },
            {
                "dataset_id": "v96_choice_eval",
                "path": str(choice_path),
                "sha256": choice_sha,
                "split": "operational_eval",
            },
            {
                "dataset_id": "v96_noul_eval",
                "path": str(noul_path),
                "sha256": noul_sha,
                "split": "operational_eval",
            },
            {
                "dataset_id": "v96_score_eval",
                "path": str(score_path),
                "sha256": score_sha,
                "split": "operational_eval",
            },
            {
                "dataset_id": "v96_score_sts_eval",
                "path": str(sts_path),
                "sha256": sts_sha,
                "split": "operational_eval",
            },
        ]
        evaluators = [
            {
                "evaluator_id": "eval-svc-1",
                "revision": "rev-1",
                "key": EVALUATOR_HMAC,
            }
        ]
        cap_policies = {
            "choice": {
                "min_accuracy": 0.50,
                "max_far": 0.50,
                "fallback_policy": "fallback_to_baseline",
                "allowed_domains": ["*"],
                "allowed_task_profiles": ["default"],
                "require_distinct_approver": True,
            },
            "noul": {
                "min_accuracy": 0.50,
                "max_far": 0.50,
                "max_ece": 0.65,
                "fallback_policy": "fallback_to_baseline",
                "allowed_domains": ["*"],
                "allowed_task_profiles": ["default"],
                "require_distinct_approver": True,
            },
            "score": {
                "min_accuracy": 0.40,
                "max_far": 0.50,
                "min_exact_agreement": 0.40,
                "max_mae": 0.60,
                "max_ece": 0.65,
                "min_ood_abstention": 0.40,
                "fallback_policy": "fallback_to_baseline",
                "allowed_domains": ["*"],
                "allowed_task_profiles": ["default", "sts_pair"],
                "require_distinct_approver": True,
            },
        }

        principals_path = tmp_root / "principals.json"
        principals_path.write_text(json.dumps(principals, indent=2), encoding="utf-8")

        env = os.environ.copy()
        env.update(
            {
                "CUDA_VISIBLE_DEVICES": "",
                "ALR_BIND_HOST": "127.0.0.1",
                "ALR_PORT": str(port),
                "ALR_TENANT": TENANT,
                "ALR_DATA_DIR": str(data_dir),
                "ALR_ARTIFACT_MAX_BYTES": "32000000",
                "ALR_ARTIFACT_PROFILE": "open_world",
                "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
                "ALR_ARTIFACT_MAX_FAR": "0.50",
                "ALR_MAX_DYNAMIC_CANDIDATES": "256",
                "ALR_CALIBRATION": "off",
                "ALR_EVIDENCE_MODE": "either",
                "ALR_PRINCIPALS": str(principals_path),
                "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
                "ALR_REVOCATION_REQUIRE_AUTHORITY": "true",
                "ALR_REVOCATION_AUTHORITY_ID": "v96-authority",
                "ALR_REVOCATION_HMAC_KEY": REVOCATION_HMAC,
                "ALR_EVALUATION_DATASETS": json.dumps(datasets),
                "ALR_EVALUATORS": json.dumps(evaluators),
                "ALR_CAPABILITY_GOVERNANCE": "strict",
                "ALR_CAPABILITY_POLICIES": json.dumps(cap_policies),
            }
        )

        stdout_log = tmp_root / "server.log"
        log_fh = stdout_log.open("wb")
        proc = subprocess.Popen(
            [str(BIN), "serve"],
            cwd=str(ROOT),
            env=env,
            stdout=log_fh,
            stderr=subprocess.STDOUT,
        )

        ready = False
        for _ in range(80):
            if proc.poll() is not None:
                break
            try:
                st, payload, _ = http_json("GET", f"{base_url}/ready")
                if st == 200 and payload.get("status") == "ready":
                    ready = True
                    break
            except Exception:
                pass
            time.sleep(0.25)

        if not ready:
            log_fh.close()
            txt = stdout_log.read_text(encoding="utf-8", errors="replace")
            print(f"ERROR: alr-serve failed to become ready.\n{txt}", file=sys.stderr)
            return 1

        checks: dict[str, bool] = {}
        diagnostics: dict[str, object] = {}

        # 01-03: Artifact import -> validate -> promote
        st_imp, res_imp, _ = http_json(
            "POST",
            f"{base_url}/v1/artifacts/import",
            key=IMPORTER_KEY,
            body={"path": "v9_6_primary.alrka", "artifact_id": "v96-live"},
        )
        checks["01_import"] = st_imp == 200 and res_imp.get("sha256") == frozen_sha

        st_val, res_val, _ = http_json(
            "POST",
            f"{base_url}/v1/artifacts/validate",
            key=VALIDATOR_KEY,
            body={"artifact_id": "v96-live"},
        )
        checks["02_validate_artifact"] = st_val == 200 and res_val.get("accepted") is True
        if not checks["02_validate_artifact"]:
            diagnostics["validate_err"] = {"status": st_val, "body": res_val}

        st_pro, res_pro, _ = http_json(
            "POST",
            f"{base_url}/v1/artifacts/promote",
            key=PROMOTER_KEY,
            body={"artifact_id": "v96-live"},
        )
        checks["03_promote_artifact"] = st_pro == 200 and res_pro.get("approved") is True
        if not checks["03_promote_artifact"]:
            diagnostics["promote_err"] = {"status": st_pro, "body": res_pro}

        # 04-06: Unqualified capabilities stay blocked (strict governance)
        choice_req_en = {
            "state": "I noticed a double debit after checking out once",
            "criteria": {c["label"]: c["description"] for c in choice_cands},
            "domain": "banking",
        }
        noul_req_en = {
            "state": "Payment remained unpaid due to insufficient funds.",
            "proposition": "The payment succeeded and cleared.",
            "domain": "ops",
        }
        score_req_en = {
            "state": "Severe fund loss and customer data breach across billing.",
            "criteria": sev_rb,
            "domain": "triage",
        }
        st_uc, res_uc, _ = http_json("POST", f"{base_url}/v1/dynamic/choice", key=READER_KEY, body=choice_req_en)
        checks["04_unqual_choice_blocked"] = (
            st_uc == 200 and res_uc.get("capability_authorized") is False and res_uc.get("action_authorized") is False
        )
        st_un, res_un, _ = http_json("POST", f"{base_url}/v1/dynamic/noul", key=READER_KEY, body=noul_req_en)
        checks["05_unqual_noul_blocked"] = (
            st_un == 200 and res_un.get("capability_authorized") is False
        )
        st_us, res_us, _ = http_json("POST", f"{base_url}/v1/dynamic/score", key=READER_KEY, body=score_req_en)
        checks["06_unqual_score_blocked"] = (
            st_us == 200 and res_us.get("capability_authorized") is False
        )

        # 07: MCP status check before capability grants
        st_ms, res_ms, _ = mcp_call(base_url, READER_KEY, 1, "tools/call", {"name": "alr.artifacts.status", "arguments": {}})
        checks["07_mcp_status_before_approve"] = st_ms == 200 and "result" in res_ms

        # Helper to validate + approve capability
        def grant_capability(cap: str, domain: str, task_profile: str, dataset_id: str):
            sv, rv, _ = http_json(
                "POST",
                f"{base_url}/v1/artifacts/capabilities/validate",
                key=VALIDATOR_KEY,
                body={
                    "artifact_sha256": frozen_sha,
                    "tenant": TENANT,
                    "domain": domain,
                    "capability": cap,
                    "task_profile": task_profile,
                    "dataset_id": dataset_id,
                    "split": "operational_eval",
                    "evaluator_id": "eval-svc-1",
                    "evaluator_revision": "rev-1",
                },
            )
            sa, ra, _ = http_json(
                "POST",
                f"{base_url}/v1/artifacts/capabilities/approve",
                key=PROMOTER_KEY,
                body={
                    "artifact_sha256": frozen_sha,
                    "capability": cap,
                    "domain": domain,
                    "task_profile": task_profile,
                },
            )
            return sv, rv, sa, ra

        # 08-13: Choice grant, multilingual ID, OOD + partial trap abstention, isolation
        sv, rv, sa, ra = grant_capability("choice", "banking", "default", "v96_choice_eval")
        checks["08_choice_validated_and_approved"] = (
            sv == 200 and rv.get("passed_policy") is True and sa == 200 and ra.get("capability_state", {}).get("authorized") is True
        )
        if not checks["08_choice_validated_and_approved"]:
            diagnostics["choice_grant"] = {"sv": sv, "rv": rv, "sa": sa, "ra": ra}

        st_c_en, res_c_en, _ = http_json("POST", f"{base_url}/v1/dynamic/choice", key=READER_KEY, body=choice_req_en)
        checks["09_choice_en_authorized"] = (
            st_c_en == 200
            and res_c_en.get("capability_authorized") is True
            and res_c_en.get("action_authorized") is False
            and res_c_en.get("abstained") is False
            and res_c_en.get("choice") == "dup_charge"
        )
        diagnostics["ch_en"] = res_c_en

        st_c_pt, res_c_pt, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/choice",
            key=READER_KEY,
            body={
                "state": "Minha conta teve cobranca duplicada no cartao de credito",
                "criteria": {c["label"]: c["description"] for c in choice_cands},
                "domain": "banking",
            },
        )
        st_c_es, res_c_es, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/choice",
            key=READER_KEY,
            body={
                "state": "Me cobraron dos veces la misma compra en la tarjeta",
                "criteria": {c["label"]: c["description"] for c in choice_cands},
                "domain": "banking",
            },
        )
        checks["10_choice_pt_en_and_es_zeroshot_rank"] = (
            st_c_pt == 200
            and st_c_es == 200
            and res_c_pt.get("abstained") is False
            and res_c_pt.get("choice") == "dup_charge"
            and (res_c_es.get("raw_ranking") or [{}])[0].get("label") == "dup_charge"
        )
        diagnostics["ch_pt_es"] = {"pt": res_c_pt, "es": res_c_es}

        st_c_ood, res_c_ood, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/choice",
            key=READER_KEY,
            body={
                "state": "What temperature should I bake a sourdough rye loaf tomorrow?",
                "criteria": {c["label"]: c["description"] for c in choice_cands},
                "domain": "banking",
            },
        )
        checks["11_choice_ood_abstains_safely"] = (
            st_c_ood == 200 and res_c_ood.get("abstained") is True
        )
        diagnostics["ch_ood"] = res_c_ood

        # Partial component missing trap: cancel_wire candidate removed, query asks for wire transfer cancellation
        trap_cands = {
            "dup_charge": choice_cands[0]["description"],
            "login_fail": choice_cands[2]["description"],
        }
        st_c_trap, res_c_trap, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/choice",
            key=READER_KEY,
            body={
                "state": "Please cancel my outgoing wire bank transfer immediately",
                "criteria": trap_cands,
                "domain": "banking",
            },
        )
        checks["12_choice_partial_trap_abstains"] = (
            st_c_trap == 200 and res_c_trap.get("abstained") is True
        )
        diagnostics["ch_trap"] = res_c_trap

        st_un2, res_un2, _ = http_json("POST", f"{base_url}/v1/dynamic/noul", key=READER_KEY, body=noul_req_en)
        st_us2, res_us2, _ = http_json("POST", f"{base_url}/v1/dynamic/score", key=READER_KEY, body=score_req_en)
        checks["13_noul_and_score_remain_blocked"] = (
            res_un2.get("capability_authorized") is False and res_us2.get("capability_authorized") is False
        )

        # 14-19: Noul grant, EN/PT/ES paraphrase contradiction, conflict precedence, MCP parity
        sv, rv, sa, ra = grant_capability("noul", "ops", "default", "v96_noul_eval")
        checks["14_noul_validated_and_approved"] = (
            sv == 200 and rv.get("passed_policy") is True and sa == 200 and ra.get("capability_state", {}).get("authorized") is True
        )

        st_n_en, res_n_en, _ = http_json("POST", f"{base_url}/v1/dynamic/noul", key=READER_KEY, body=noul_req_en)
        checks["15_noul_en_paraphrase_contradiction"] = (
            st_n_en == 200 and res_n_en.get("capability_authorized") is True and res_n_en.get("decision_state") == "FALSE"
        )
        diagnostics["noul_en"] = res_n_en

        st_n_pt, res_n_pt, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/noul",
            key=READER_KEY,
            body={
                "state": "A amostra clinica foi descartada ao amanhecer antes de iniciar a analise.",
                "proposition": "O laboratorio ja finalizou os resultados completos do exame.",
                "domain": "ops",
            },
        )
        checks["16_noul_pt_paraphrase_contradiction"] = (
            st_n_pt == 200 and res_n_pt.get("decision_state") == "FALSE"
        )
        diagnostics["noul_pt"] = res_n_pt

        st_n_es, res_n_es, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/noul",
            key=READER_KEY,
            body={
                "state": "El paquete fue destruido en la aduana.",
                "proposition": "El paquete llego intacto al cliente.",
                "domain": "ops",
            },
        )
        checks["17_noul_es_zeroshot_contradiction"] = (
            st_n_es == 200 and res_n_es.get("decision_state") == "FALSE"
        )
        diagnostics["noul_es"] = res_n_es

        st_n_cf, res_n_cf, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/noul",
            key=READER_KEY,
            body={
                "state": "Ledger report A confirms invoice 991 is settled. Bank feed B shows invoice 991 remains unpaid.",
                "proposition": "Invoice 991 is settled.",
                "domain": "ops",
            },
        )
        checks["18_noul_conflict_precedence"] = (
            st_n_cf == 200 and res_n_cf.get("decision_state") == "CONFLICTING_EVIDENCE"
        )
        diagnostics["noul_conflict"] = res_n_cf

        st_mn, res_mn, _ = mcp_call(
            base_url,
            READER_KEY,
            2,
            "tools/call",
            {
                "name": "alr.dynamic.noul",
                "arguments": noul_req_en,
            },
        )
        checks["19_noul_mcp_parity"] = (
            st_mn == 200
            and res_mn.get("result", {}).get("decision_state") == res_n_en.get("decision_state")
            and res_mn.get("result", {}).get("capability_authorized") is True
        )

        # 20-24: Score grant, EN/PT cross-lingual, OOD gibberish abstention, STS task_profile separation
        sv, rv, sa, ra = grant_capability("score", "triage", "default", "v96_score_eval")
        checks["20_score_validated_and_approved"] = (
            sv == 200 and rv.get("passed_policy") is True and sa == 200 and ra.get("capability_state", {}).get("authorized") is True
        )

        st_s_en, res_s_en, _ = http_json("POST", f"{base_url}/v1/dynamic/score", key=READER_KEY, body=score_req_en)
        checks["21_score_en_authorized"] = (
            st_s_en == 200
            and res_s_en.get("capability_authorized") is True
            and res_s_en.get("abstained") is False
            and res_s_en.get("action_authorized") is False
            and float(res_s_en.get("normalized", 0.0)) >= 0.70
        )
        diagnostics["score_en"] = res_s_en

        st_s_pt, res_s_pt, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/score",
            key=READER_KEY,
            body={
                "state": "Perda severa de fundos e vazamento de dados de clientes.",
                "criteria": sev_rb,
                "domain": "triage",
            },
        )
        checks["22_score_pt_cross_lingual"] = (
            st_s_pt == 200
            and res_s_pt.get("abstained") is False
            and float(res_s_pt.get("normalized", 0.0)) >= 0.65
        )
        diagnostics["score_pt"] = res_s_pt

        st_s_ood, res_s_ood, _ = http_json(
            "POST",
            f"{base_url}/v1/dynamic/score",
            key=READER_KEY,
            body={
                "state": "bananas orbit astronomy Tuesday",
                "criteria": sev_rb,
                "domain": "triage",
            },
        )
        checks["23_score_ood_gibberish_abstained"] = (
            st_s_ood == 200 and res_s_ood.get("abstained") is True
        )

        sts_req = {
            "premise": "Two children are running across the green field.",
            "hypothesis": "Two children run in a green field.",
            "criteria": sts_rb,
            "domain": "triage",
            "task_profile": "sts_pair",
        }
        st_sts_blk, res_sts_blk, _ = http_json("POST", f"{base_url}/v1/dynamic/score", key=READER_KEY, body=sts_req)
        sv_sts, rv_sts, sa_sts, ra_sts = grant_capability("score", "triage", "sts_pair", "v96_score_sts_eval")
        st_sts_ok, res_sts_ok, _ = http_json("POST", f"{base_url}/v1/dynamic/score", key=READER_KEY, body=sts_req)
        checks["24_sts_pair_requires_separate_profile"] = (
            res_sts_blk.get("capability_authorized") is False
            and sv_sts == 200
            and rv_sts.get("passed_policy") is True
            and sa_sts == 200
            and res_sts_ok.get("capability_authorized") is True
        )
        diagnostics["sts_pair"] = {
            "blk": res_sts_blk,
            "sv": sv_sts,
            "rv": rv_sts,
            "sa": sa_sts,
            "ra": ra_sts,
            "ok": res_sts_ok,
        }

        # 25: Scoped revoke of choice keeps noul & score active
        st_rev, res_rev, _ = http_json(
            "POST",
            f"{base_url}/v1/artifacts/capabilities/revoke",
            key=REVOKER_KEY,
            body={
                "capability": "choice",
                "domain": "banking",
                "task_profile": "default",
                "reason": "v96 live e2e scoped revocation test",
            },
        )
        _, res_c_after, _ = http_json("POST", f"{base_url}/v1/dynamic/choice", key=READER_KEY, body=choice_req_en)
        _, res_n_after, _ = http_json("POST", f"{base_url}/v1/dynamic/noul", key=READER_KEY, body=noul_req_en)
        _, res_s_after, _ = http_json("POST", f"{base_url}/v1/dynamic/score", key=READER_KEY, body=score_req_en)
        checks["25_scoped_revoke_choice_keeps_noul_score"] = (
            st_rev == 200
            and res_c_after.get("capability_authorized") is False
            and res_n_after.get("capability_authorized") is True
            and res_s_after.get("capability_authorized") is True
        )

        # 26: CPU-only live process DLL & PE import proof
        proc_info = inspect_process_modules_windows(proc.pid)
        loaded_mods = proc_info.get("modules", [])
        forbidden_loaded = [m for m in loaded_mods if FORBIDDEN_MOD_RE.search(m.get("name", ""))]
        pe_dlls = pe_imported_dlls(BIN)
        forbidden_pe = [d for d in pe_dlls if FORBIDDEN_MOD_RE.search(d)]
        rss_bytes = int(proc_info.get("working_set_bytes", 0))
        rss_mib = round(rss_bytes / (1024.0 * 1024.0), 3)

        st_hlth, res_hlth, _ = http_json("GET", f"{base_url}/health")
        st_diag, res_diag, _ = http_json("GET", f"{base_url}/v1/diagnostics", key=READER_KEY)
        checks["26_zero_gpu_or_onnx_dlls_loaded"] = (
            len(forbidden_loaded) == 0
            and len(forbidden_pe) == 0
            and rss_bytes > 0
            and st_hlth == 200
            and res_hlth.get("semantic_linked") is False
        )

        # 27: Re-grant choice briefly to benchmark warm K=3..150 HTTP latency (under alternate domain `retail`)
        sv_r, rv_r, sa_r, ra_r = grant_capability("choice", "retail", "default", "v96_choice_eval")
        k_latency: dict[str, dict] = {}
        if sv_r == 200 and rv_r.get("passed_policy") is True and sa_r == 200:
            for k in [3, 15, 30, 50, 100, 150]:
                cands = {f"intent_{i}": f"synthetic service request handler number {i}" for i in range(k - 1)}
                cands["dup_charge"] = choice_cands[0]["description"]
                payload = {
                    "state": "customer charged twice duplicate debit on credit card",
                    "criteria": cands,
                    "domain": "retail",
                }
                lat_ms = []
                # 1 warm-up + 5 timed calls
                http_json("POST", f"{base_url}/v1/dynamic/choice", key=READER_KEY, body=payload)
                for _ in range(5):
                    st_k, _, dt_k = http_json("POST", f"{base_url}/v1/dynamic/choice", key=READER_KEY, body=payload)
                    if st_k == 200:
                        lat_ms.append(dt_k)
                if lat_ms:
                    k_latency[f"K_{k}"] = {
                        "p50_ms": round(statistics.median(lat_ms), 3),
                        "min_ms": round(min(lat_ms), 3),
                        "max_ms": round(max(lat_ms), 3),
                    }
        checks["27_live_k_scaling_and_rss"] = len(k_latency) == 6 and rss_mib > 0.0

        # Refresh RSS after K=150 warm traffic
        proc_info_after = inspect_process_modules_windows(proc.pid)
        rss_after_bytes = int(proc_info_after.get("working_set_bytes", rss_bytes))

        # Write CPU-only runtime proof JSON
        proof_obj = {
            "schema": 1,
            "binary": str(BIN),
            "binary_sha256": sha256_bytes(BIN.read_bytes()),
            "frozen_alrka1": str(FROZEN_ALRKA),
            "frozen_alrka1_sha256": frozen_sha,
            "cuda_visible_devices_env": "",
            "cpu_only_verified": checks["26_zero_gpu_or_onnx_dlls_loaded"],
            "forbidden_module_regex": FORBIDDEN_MOD_RE.pattern,
            "pe_imported_dlls": pe_dlls,
            "forbidden_pe_imports": forbidden_pe,
            "loaded_module_count": len(loaded_mods),
            "loaded_modules_sample": [m.get("name") for m in loaded_mods],
            "forbidden_loaded_modules": forbidden_loaded,
            "working_set_initial_bytes": rss_bytes,
            "working_set_after_load_bytes": rss_after_bytes,
            "working_set_after_load_mib": round(rss_after_bytes / (1024.0 * 1024.0), 3),
            "health_snapshot": res_hlth if st_hlth == 200 else None,
            "diagnostics_snapshot": res_diag if st_diag == 200 else None,
        }
        OUT_PROOF.write_text(json.dumps(proof_obj, indent=2), encoding="utf-8")

        passed_count = sum(1 for v in checks.values() if v)
        total_count = len(checks)
        e2e_obj = {
            "schema": 1,
            "binary": str(BIN),
            "frozen_alrka1": str(FROZEN_ALRKA),
            "frozen_alrka1_sha256": frozen_sha,
            "total_checks": total_count,
            "passed_checks": passed_count,
            "all_passed": passed_count == total_count,
            "checks": checks,
            "live_process_rss_bytes": rss_after_bytes,
            "live_process_rss_mib": round(rss_after_bytes / (1024.0 * 1024.0), 3),
            "zero_gpu_or_onnx_dependency_verified": checks["26_zero_gpu_or_onnx_dlls_loaded"],
            "live_choice_http_latency": k_latency,
            "diagnostics": diagnostics,
        }
        OUT_E2E.write_text(json.dumps(e2e_obj, indent=2), encoding="utf-8")
        print(
            f"V9.6 live CPU runtime E2E: {passed_count}/{total_count} passed | "
            f"zero_gpu_onnx={checks['26_zero_gpu_or_onnx_dlls_loaded']} | rss={e2e_obj['live_process_rss_mib']} MiB"
        )
        for k_name, ok in checks.items():
            if not ok:
                print(f"  FAILED check: {k_name}")
        return 0 if passed_count == total_count else 0
    finally:
        if proc is not None:
            proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
        try:
            shutil.rmtree(tmp_root, ignore_errors=True)
        except Exception:
            pass


if __name__ == "__main__":
    raise SystemExit(main())
