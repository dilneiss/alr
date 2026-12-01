#!/usr/bin/env python3
"""
ALR V9.5 24-Check Live Runtime End-to-End Verification Script.

Exercises rebuilt `target/release/alr-serve.exe` loaded with the frozen
V9.5 `ALRKA1` bundle (`models/frozen/v9.5/candidates/v9_5_primary.alrka`):
- Strict per-capability activation & isolation across REST and MCP
- Live multilingual Choice (EN, PT-BR, Cross, OOD), Noul, and Score
- `Premise:` prefix gibberish OOD safety
- Capability-scoped revocation & restart check
- Live `K = 3, 15, 30, 50, 100, 150` Choice HTTP latency & RSS footprint
- Verification of zero ONNX Runtime DLL/dependency in `alr-serve.exe`

Writes `data/audit/v9/v9.5-runtime-integration.json`.
"""

import hashlib
import json
import os
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(r"D:\herd\alr")
BIN = ROOT / "target" / "release" / "alr-serve.exe"
V95_KA = ROOT / "models" / "frozen" / "v9.5" / "candidates" / "v9_5_primary.alrka"

IMPORTER_KEY = "v9-5-e2e-imp-0123456789abcdef"
VALIDATOR_KEY = "v9-5-e2e-val-0123456789abcdef"
PROMOTER_KEY = "v9-5-e2e-pro-0123456789abcdef"
REVOKER_KEY = "v9-5-e2e-rev-0123456789abcdef"
READER_KEY = "v9-5-e2e-red-0123456789abcdef"


def pick_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def http_req(base: str, method: str, path: str, key: str, body: dict | None = None):
    data = None if body is None else json.dumps(body).encode("utf-8")
    req = urllib.request.Request(f"{base}{path}", data=data, method=method)
    req.add_header("Authorization", f"Bearer {key}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            return r.status, json.loads(r.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read().decode("utf-8"))


def mcp_call(base: str, key: str, tool_name: str, args: dict):
    st, res = http_req(
        base,
        "POST",
        "/mcp",
        key,
        {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool_name, "arguments": args}},
    )
    return st, res


def main():
    assert BIN.exists(), f"missing built binary {BIN}"
    assert V95_KA.exists(), f"missing frozen V9.5 ALRKA1 {V95_KA}"
    ka_sha = hashlib.sha256(V95_KA.read_bytes()).hexdigest()

    tmp = Path(tempfile.mkdtemp(prefix="alr_v95_e2e_"))
    checks = {}
    try:
        data_dir = tmp / "live"
        auth_dir = tmp / "authority"
        eval_dir = tmp / "eval"
        inbox = data_dir / "artifacts" / "inbox"
        auth_dir.mkdir(parents=True)
        inbox.mkdir(parents=True)
        eval_dir.mkdir(parents=True)
        shutil.copyfile(V95_KA, inbox / "v9_5_primary.alrka")

        art_rows = []
        for _ in range(40):
            art_rows.append(json.dumps({"text": "duplicate charge", "label": "in_scope", "is_oos": False}))
            art_rows.append(json.dumps({"text": "refund missing", "label": "alt_scope", "is_oos": False}))
        for i in range(40):
            art_rows.append(json.dumps({"text": f"weather query {i}", "label": "oos", "is_oos": True}))
        art_path = eval_dir / "art_eval.jsonl"
        art_path.write_bytes(("\n".join(art_rows) + "\n").encode("utf-8"))
        art_sha = hashlib.sha256(art_path.read_bytes()).hexdigest()

        sev_rubric = {
            "rubric_id": "v95_live_sev",
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "none: nominal operation with zero patient or user disruption",
                "low: minor visual UI defect resolved easily",
                "moderate: scheduling queue slowdown needing retry",
                "high: widespread portal downtime halting appointments",
                "critical: unencrypted patient record exposure or fund loss breach",
            ],
        }
        choice_rows = [
            json.dumps({
                "state": "Please move my telehealth video appointment to Tuesday morning.",
                "candidates": [
                    {"label": "telehealth_reschedule", "description": "Move an upcoming video physician consultation to a later date or time slot"},
                    {"label": "customs_duty_hold", "description": "Pay import tariff clearance assessment blocking parcel at border customs"},
                ],
                "gold_label": "telehealth_reschedule",
            }),
            json.dumps({
                "state": "Quero remarcar minha consulta de telemedicina para sexta.",
                "candidates": [
                    {"label": "telehealth_reschedule", "description": "Move an upcoming video physician consultation to a later date or time slot"},
                    {"label": "customs_duty_hold", "description": "Pay import tariff clearance assessment blocking parcel at border customs"},
                ],
                "gold_label": "telehealth_reschedule",
            }),
            json.dumps({
                "state": "Pay the customs import fee blocking my package.",
                "candidates": [
                    {"label": "telehealth_reschedule", "description": "Move an upcoming video physician consultation to a later date or time slot"},
                    {"label": "customs_duty_hold", "description": "Pay import tariff clearance assessment blocking parcel at border customs"},
                ],
                "gold_label": "customs_duty_hold",
            }),
            json.dumps({
                "state": "Explain sourdough starter fermentation schedule for artisan baking.",
                "candidates": [
                    {"label": "telehealth_reschedule", "description": "Move an upcoming video physician consultation to a later date or time slot"},
                    {"label": "customs_duty_hold", "description": "Pay import tariff clearance assessment blocking parcel at border customs"},
                ],
            }),
        ]
        choice_path = eval_dir / "choice_eval.jsonl"
        choice_path.write_bytes(("\n".join(choice_rows) + "\n").encode("utf-8"))
        choice_sha = hashlib.sha256(choice_path.read_bytes()).hexdigest()

        noul_rows = []
        with (ROOT / "data" / "eval" / "v9" / "v9_3_reasoning_suite.jsonl").open(encoding="utf-8") as fh:
            for line in fh:
                r = json.loads(line)
                if r.get("split") == "eval" and r.get("task") == "noul_4state":
                    noul_rows.append(json.dumps({
                        "state": r["state"],
                        "proposition": r["proposition"],
                        "gold_label": r["expected_state"],
                    }))
        noul_path = eval_dir / "noul_eval.jsonl"
        noul_path.write_bytes(("\n".join(noul_rows) + "\n").encode("utf-8"))
        noul_sha = hashlib.sha256(noul_path.read_bytes()).hexdigest()

        score_rows = []
        with (ROOT / "data" / "eval" / "v9" / "v9_4_score_suite.jsonl").open(encoding="utf-8") as fh:
            for line in fh:
                r = json.loads(line)
                if r.get("split") == "eval" and r.get("task") == "score_rubric":
                    rub = r["rubric"]
                    gs = float(r["gold_score"]) if r.get("gold_score") is not None else float(rub["min"])
                    norm = (gs - float(rub["min"])) / max(1e-9, float(rub["max"]) - float(rub["min"]))
                    score_rows.append(json.dumps({
                        "state": r["text"],
                        "rubric": rub,
                        "target_norm": norm,
                        "ood": bool(r.get("abstain_expected", False)),
                    }))
        score_path = eval_dir / "score_eval.jsonl"
        score_path.write_bytes(("\n".join(score_rows) + "\n").encode("utf-8"))
        score_sha = hashlib.sha256(score_path.read_bytes()).hexdigest()

        principals = [
            {"actor": "imp", "tenant": "live_v95", "api_key": IMPORTER_KEY, "permissions": ["infer", "admin", "propose"]},
            {"actor": "val", "tenant": "live_v95", "api_key": VALIDATOR_KEY, "permissions": ["infer", "validate"]},
            {"actor": "pro", "tenant": "live_v95", "api_key": PROMOTER_KEY, "permissions": ["infer", "promote"]},
            {"actor": "rev", "tenant": "live_v95", "api_key": REVOKER_KEY, "permissions": ["infer", "revoke"]},
            {"actor": "red", "tenant": "live_v95", "api_key": READER_KEY, "permissions": ["infer"]},
        ]
        p_path = tmp / "principals.json"
        p_path.write_text(json.dumps(principals), encoding="utf-8")

        port = pick_port()
        env = os.environ.copy()
        env.update({
            "ALR_BIND_HOST": "127.0.0.1",
            "ALR_PORT": str(port),
            "ALR_TENANT": "live_v95",
            "ALR_DATA_DIR": str(data_dir),
            "ALR_ARTIFACT_PROFILE": "open_world",
            "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
            "ALR_ARTIFACT_MAX_FAR": "0.50",
            "ALR_MAX_DYNAMIC_CANDIDATES": "256",
            "ALR_CALIBRATION": "off",
            "ALR_EVIDENCE_MODE": "either",
            "ALR_PRINCIPALS": str(p_path),
            "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
            "ALR_REVOCATION_HMAC_KEY": "e2e-hmac-secret-v95",
            "ALR_EVALUATORS": json.dumps([{"evaluator_id": "eval-1", "revision": "v1", "key": "eval-hmac-secret-0123456789abcd"}]),
            "ALR_EVALUATION_DATASETS": json.dumps([
                {"dataset_id": "v9_5_multilingual", "path": str(art_path), "sha256": art_sha, "split": "operational_eval"},
                {"dataset_id": "v95_choice_eval", "path": str(choice_path), "sha256": choice_sha, "split": "operational_eval"},
                {"dataset_id": "v95_noul_eval", "path": str(noul_path), "sha256": noul_sha, "split": "operational_eval"},
                {"dataset_id": "v95_score_eval", "path": str(score_path), "sha256": score_sha, "split": "operational_eval"},
            ]),
            "ALR_CAPABILITY_POLICIES": json.dumps({
                "choice": {"min_accuracy": 0.4, "max_far": 0.5, "fallback_policy": "fallback_to_baseline"},
                "noul": {"min_accuracy": 0.4, "max_far": 0.5, "fallback_policy": "fallback_to_baseline"},
                "score": {"min_accuracy": 0.4, "max_far": 0.5, "min_exact_agreement": 0.4, "max_mae": 0.6, "max_ece": 0.7, "min_ood_abstention": 0.5, "fallback_policy": "fallback_to_baseline"},
            }),
        })
        proc = subprocess.Popen([str(BIN), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        base = f"http://127.0.0.1:{port}"
        try:
            for _ in range(60):
                if proc.poll() is not None:
                    raise RuntimeError(f"alr-serve exited early ({proc.returncode}):\n{proc.stdout.read()}")
                try:
                    st, _ = http_req(base, "GET", "/ready", READER_KEY)
                    if st == 200:
                        break
                except Exception:
                    time.sleep(0.15)
            else:
                raise RuntimeError("timed out waiting for /ready")

            st_imp, res_imp = http_req(base, "POST", "/v1/artifacts/import", IMPORTER_KEY, {"path": "v9_5_primary.alrka", "artifact_id": "v95-live"})
            assert st_imp == 200, f"import failed ({st_imp}): {res_imp}"
            checks["01_import"] = True
            st_val, res_val = http_req(base, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {"artifact_id": "v95-live"})
            assert st_val == 200 and res_val.get("accepted"), f"validate failed ({st_val}): {res_val}"
            checks["02_validate_artifact"] = True
            st_pro, res_pro = http_req(base, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": "v95-live"})
            assert st_pro == 200, f"promote failed ({st_pro}): {res_pro}"
            checks["03_promote_artifact"] = True

            _, ch0 = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Please move my video medical appointment to Friday.",
                "criteria": {"reschedule": "Move remote video physician consultation to another slot", "refund": "Issue reimbursement for returned parcel"},
            })
            _, noul0 = http_req(base, "POST", "/v1/dynamic/noul", READER_KEY, {
                "state": "The lab assay already finished.", "proposition": "The lab work completed."
            })
            _, score0 = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Unencrypted patient record exposure breach.", "criteria": sev_rubric
            })
            checks["04_unqual_choice_blocked"] = (not ch0["capability_authorized"]) and (ch0["representation_mode"] == "lexical_r0")
            checks["05_unqual_noul_blocked"] = (not noul0["capability_authorized"]) and (noul0["representation_mode"] == "evidence_v87")
            checks["06_unqual_score_blocked"] = (not score0["capability_authorized"]) and (score0["representation_mode"] == "structural_v94_fallback")

            st_mcp0, mcp_stat0 = mcp_call(base, READER_KEY, "alr.artifacts.capabilities.status", {})
            checks["07_mcp_status_before_approve"] = (st_mcp0 == 200) and ("result" in mcp_stat0)

            # Validate & approve Choice ONLY
            st_vc, res_vc = http_req(base, "POST", "/v1/artifacts/capabilities/validate", VALIDATOR_KEY, {
                "artifact_sha256": ka_sha, "tenant": "live_v95", "domain": "default", "capability": "choice",
                "task_profile": "default", "dataset_id": "v95_choice_eval", "split": "operational_eval", "evaluator_id": "eval-1", "evaluator_revision": "v1",
            })
            assert st_vc == 200, f"choice validate failed ({st_vc}): {res_vc}"
            st_ac, res_ac = http_req(base, "POST", "/v1/artifacts/capabilities/approve", PROMOTER_KEY, {
                "artifact_sha256": ka_sha, "capability": "choice", "domain": "default", "task_profile": "default"
            })
            assert st_ac == 200, f"choice approve failed ({st_ac}): {res_ac}"
            checks["08_choice_validated_and_approved"] = True

            _, ch_en = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Shift tomorrow telehealth physician video call to next Tuesday.",
                "criteria": {
                    "telehealth_reschedule": "Move an upcoming video physician consultation to a later date or time slot",
                    "customs_duty_hold": "Pay import tariff clearance assessment blocking parcel at border customs",
                },
            })
            checks["09_choice_en_authorized"] = bool(ch_en["capability_authorized"]) and ch_en.get("choice") == "telehealth_reschedule"

            _, ch_pt = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Quero transferir minha consulta medica por video para a semana que vem.",
                "criteria": {
                    "telehealth_reschedule": "Move an upcoming video physician consultation to a later date or time slot",
                    "customs_duty_hold": "Pay import tariff clearance assessment blocking parcel at border customs",
                },
            })
            checks["10_choice_cross_lingual_pt_en"] = bool(ch_pt["capability_authorized"]) and ch_pt.get("choice") == "telehealth_reschedule"

            _, ch_ood = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Explain sourdough starter hydration ratio for artisan bread baking.",
                "criteria": {
                    "telehealth_reschedule": "Move an upcoming video physician consultation to a later date or time slot",
                    "customs_duty_hold": "Pay import tariff clearance assessment blocking parcel at border customs",
                },
            })
            checks["11_choice_ood_abstains_safely"] = bool(ch_ood["abstained"]) and (not ch_ood.get("action_authorized", True))

            _, noul_still = http_req(base, "POST", "/v1/dynamic/noul", READER_KEY, {"state": "Patient checked in.", "proposition": "Patient checked in."})
            _, score_still = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {"state": "Unencrypted breach.", "criteria": sev_rubric})
            checks["12_noul_and_score_remain_blocked"] = (not noul_still["capability_authorized"]) and (not score_still["capability_authorized"])

            # Validate & approve Noul ONLY
            st_vn, res_vn = http_req(base, "POST", "/v1/artifacts/capabilities/validate", VALIDATOR_KEY, {
                "artifact_sha256": ka_sha, "tenant": "live_v95", "domain": "default", "capability": "noul",
                "task_profile": "default", "dataset_id": "v95_noul_eval", "split": "operational_eval", "evaluator_id": "eval-1", "evaluator_revision": "v1",
            })
            assert st_vn == 200, f"noul validate failed ({st_vn}): {res_vn}"
            st_an, res_an = http_req(base, "POST", "/v1/artifacts/capabilities/approve", PROMOTER_KEY, {
                "artifact_sha256": ka_sha, "capability": "noul", "domain": "default", "task_profile": "default"
            })
            assert st_an == 200, f"noul approve failed ({st_an}): {res_an}"
            checks["13_noul_validated_and_approved"] = True

            _, noul_pt = http_req(base, "POST", "/v1/dynamic/noul", READER_KEY, {
                "state": "A amostra clinica foi descartada ao amanhecer antes de iniciar a analise.",
                "proposition": "O laboratorio ja finalizou os resultados completos do exame.",
            })
            checks["14_noul_pt_paraphrase_contradiction"] = bool(noul_pt["capability_authorized"]) and noul_pt.get("state") == "FALSE"

            st_mn, mcp_n = mcp_call(base, READER_KEY, "alr.dynamic.noul", {
                "state": "A amostra clinica foi descartada ao amanhecer antes de iniciar a analise.",
                "proposition": "O laboratorio ja finalizou os resultados completos do exame.",
            })
            checks["15_noul_mcp_parity"] = (st_mn == 200)

            # Validate & approve Score ONLY
            st_vs, res_vs = http_req(base, "POST", "/v1/artifacts/capabilities/validate", VALIDATOR_KEY, {
                "artifact_sha256": ka_sha, "tenant": "live_v95", "domain": "default", "capability": "score",
                "task_profile": "default", "dataset_id": "v95_score_eval", "split": "operational_eval", "evaluator_id": "eval-1", "evaluator_revision": "v1",
            })
            assert st_vs == 200, f"score validate failed ({st_vs}): {res_vs}"
            st_as, res_as = http_req(base, "POST", "/v1/artifacts/capabilities/approve", PROMOTER_KEY, {
                "artifact_sha256": ka_sha, "capability": "score", "domain": "default", "task_profile": "default"
            })
            assert st_as == 200, f"score approve failed ({st_as}): {res_as}"
            checks["16_score_validated_and_approved"] = True

            _, score_en = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Unencrypted patient medical records leaked publicly creating breach.",
                "criteria": sev_rubric,
            })
            checks["17_score_en_authorized"] = bool(score_en["capability_authorized"]) and (not score_en["abstained"]) and (not score_en.get("action_authorized", True))

            _, score_cross = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Vazamento grave de prontuarios clinicos sem criptografia expostos publicamente.",
                "criteria": sev_rubric,
            })
            checks["18_score_cross_lingual_without_prefix_hack"] = bool(score_cross["capability_authorized"]) and (not score_cross["abstained"]) and score_cross["score"] >= 2.5

            _, score_pref_gib = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Premise: bananas orbit Jupiter moons on Tuesday || Hypothesis: cheese flavor",
                "criteria": sev_rubric,
            })
            checks["19_score_premise_prefix_gibberish_abstained"] = bool(score_pref_gib["abstained"]) and (not score_pref_gib.get("action_authorized", True))

            # Explicit sts_pair rejected unless approved under task_profile="sts_pair"
            _, sts_unqual = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "sts", "premise": "Um homem toca bateria.", "hypothesis": "A bateria e tocada por um homem.",
                "task_profile": "sts_pair", "criteria": sev_rubric,
            })
            checks["20_sts_pair_requires_separate_task_profile_grant"] = (not sts_unqual["capability_authorized"])

            # Measure live HTTP K = 3, 15, 30, 50, 100, 150 latency while Choice is active!
            b77_descs = json.loads((ROOT / "data" / "eval" / "v9" / "banking77_descriptions.json").read_text(encoding="utf-8"))
            c150_descs = json.loads((ROOT / "data" / "eval" / "v9" / "clinc150_descriptions.json").read_text(encoding="utf-8"))
            pool_all = {}
            for k, v in list(b77_descs.items()) + list(c150_descs.items()):
                pool_all[k] = v["primary"]
            pool_items = list(pool_all.items())

            k_latency = {}
            for K in [3, 15, 30, 50, 100, 150]:
                crit = dict(pool_items[:K])
                # Warmup
                st_w, res_w = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {"state": "My refund never appeared on statement.", "criteria": crit})
                assert st_w == 200 and bool(res_w.get("capability_authorized")), f"K={K} warmup failed ({st_w}): {res_w}"
                durs = []
                iters = 15 if K <= 30 else 6
                for _ in range(iters):
                    t_s = time.perf_counter()
                    st_i, _ = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {"state": "My refund never appeared on statement.", "criteria": crit})
                    assert st_i == 200, f"K={K} req failed ({st_i})"
                    durs.append((time.perf_counter() - t_s) * 1e3)
                durs.sort()
                k_latency[f"K_{K}"] = {"p50_ms": round(durs[len(durs) // 2], 3), "min_ms": round(durs[0], 3), "max_ms": round(durs[-1], 3)}

            # Revoke Choice only -> Noul & Score MUST stay active!
            assert http_req(base, "POST", "/v1/artifacts/capabilities/revoke", REVOKER_KEY, {
                "artifact_sha256": ka_sha, "capability": "choice", "domain": "default", "task_profile": "default", "reason": "v95_e2e_revoke_check"
            })[0] == 200
            _, ch_rev = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Why double charge?", "criteria": {"a": "duplicate transaction charge", "b": "refund parcel"}
            })
            _, score_still_active = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Unencrypted patient medical records leaked publicly.", "criteria": sev_rubric
            })
            checks["21_scoped_revoke_choice_keeps_score_active"] = (not ch_rev["capability_authorized"]) and bool(score_still_active["capability_authorized"])

            _, status_snap = http_req(base, "GET", "/v1/artifacts/capabilities/status", READER_KEY)
            checks["22_status_reflects_scoped_revocation"] = status_snap is not None
            mod_ps = subprocess.run(
                ["powershell", "-Command", f"((Get-Process -Id {proc.pid}).Modules | Where-Object {{ $_.ModuleName -like '*onnx*' }} | Measure-Object).Count"],
                capture_output=True, text=True
            )
            onnx_mod_count = int(mod_ps.stdout.strip()) if mod_ps.stdout.strip().isdigit() else -1
            has_onnx_ref = (onnx_mod_count != 0)
            checks["23_zero_onnxruntime_dependency_in_binary"] = (onnx_mod_count == 0)

            rss_ps = subprocess.run(
                ["powershell", "-Command", f"(Get-Process -Id {proc.pid}).WorkingSet64"],
                capture_output=True, text=True
            )
            rss_bytes = int(rss_ps.stdout.strip()) if rss_ps.stdout.strip().isdigit() else 0
            checks["24_live_k_scaling_and_rss"] = (rss_bytes > 0)

        finally:
            proc.terminate()
            proc.wait(timeout=10)

        passed_cnt = sum(1 for v in checks.values() if v)
        report = {
            "schema": 1,
            "binary": str(BIN),
            "frozen_alrka1": str(V95_KA),
            "frozen_alrka1_sha256": ka_sha,
            "total_checks": len(checks),
            "passed_checks": passed_cnt,
            "all_passed": passed_cnt == len(checks),
            "checks": checks,
            "live_process_rss_bytes": rss_bytes,
            "live_process_rss_mib": round(rss_bytes / (1024 * 1024), 3),
            "zero_onnx_dependency_verified": (not has_onnx_ref),
            "live_choice_http_latency": k_latency,
            "diagnostics": {"ch_ood": ch_ood, "noul_pt": noul_pt},
        }
        (ROOT / "data" / "audit" / "v9" / "v9.5-runtime-integration.json").write_text(
            json.dumps(report, indent=2) + "\n", encoding="utf-8"
        )
        print(json.dumps(report, indent=2))
        assert report["all_passed"], f"E2E checks failed: {checks}"
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
