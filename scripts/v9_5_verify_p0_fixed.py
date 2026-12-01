"""Verify V9.5 Track A fixes live against rebuilt target/release/alr-serve.exe and emit P0 audit JSONs."""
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
V94_KA = ROOT / "models" / "frozen" / "v9.4" / "candidates" / "v9_4_winner.alrka"

IMPORTER_KEY = "v9-5-live-imp-0123456789abcdef"
VALIDATOR_KEY = "v9-5-live-val-0123456789abcdef"
PROMOTER_KEY = "v9-5-live-pro-0123456789abcdef"
REVOKER_KEY = "v9-5-live-rev-0123456789abcdef"
READER_KEY = "v9-5-live-red-0123456789abcdef"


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
        with urllib.request.urlopen(req, timeout=15) as r:
            return r.status, json.loads(r.read().decode("utf-8"))
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read().decode("utf-8"))


def main():
    assert BIN.exists(), f"missing built binary {BIN}"
    ka_bytes = V94_KA.read_bytes()
    ka_sha = hashlib.sha256(ka_bytes).hexdigest()

    tmp = Path(tempfile.mkdtemp(prefix="alr_v95_p0_live_"))
    try:
        data_dir = tmp / "live"
        auth_dir = tmp / "authority"
        eval_dir = tmp / "eval"
        inbox = data_dir / "artifacts" / "inbox"
        auth_dir.mkdir(parents=True)
        inbox.mkdir(parents=True)
        eval_dir.mkdir(parents=True)
        shutil.copyfile(V94_KA, inbox / "v9_4_winner.alrka")

        # Write pinned datasets matching v9_4_winner classes
        art_rows = []
        for _ in range(60):
            art_rows.append(json.dumps({"text": "duplicate charge", "label": "in_scope", "is_oos": False}))
            art_rows.append(json.dumps({"text": "refund missing", "label": "alt_scope", "is_oos": False}))
        for i in range(60):
            art_rows.append(json.dumps({"text": f"weather forecast query {i}", "label": "oos", "is_oos": True}))
        art_path = eval_dir / "art_eval.jsonl"
        art_path.write_bytes(("\n".join(art_rows) + "\n").encode("utf-8"))
        art_sha = hashlib.sha256(art_path.read_bytes()).hexdigest()

        sev_rubric = {
            "rubric_id": "sev_live",
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "compliant: normal operation without impact",
                "watch: minor ui glitch quickly resolved",
                "deviation: delayed processing affecting orders",
                "outage: major service block halting checkout",
                "critical: severe fund loss or customer data breach",
            ],
        }
        score_rows = [
            json.dumps({"state": "Normal operation without impact.", "rubric": sev_rubric, "target_norm": 0.0, "ood": False}),
            json.dumps({"state": "Severe fund loss or customer data breach.", "rubric": sev_rubric, "target_norm": 1.0, "ood": False}),
            json.dumps({"state": "bananas orbit galaxies astronomia", "rubric": sev_rubric, "ood": True}),
        ]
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
            "ALR_CALIBRATION": "off",
            "ALR_EVIDENCE_MODE": "either",
            "ALR_PRINCIPALS": str(p_path),
            "ALR_REVOCATION_AUTHORITY_DIR": str(auth_dir),
            "ALR_REVOCATION_HMAC_KEY": "live-hmac-secret-2026",
            "ALR_EVALUATORS": json.dumps([{"evaluator_id": "eval-1", "revision": "v1", "key": "eval-hmac-secret-0123456789abcd"}]),
            "ALR_EVALUATION_DATASETS": json.dumps([
                {"dataset_id": "v9_4_bilingual_score", "path": str(art_path), "sha256": art_sha, "split": "operational_eval"},
                {"dataset_id": "score_ds", "path": str(score_path), "sha256": score_sha, "split": "operational_eval"},
            ]),
            "ALR_CAPABILITY_POLICIES": json.dumps({
                "choice": {"min_accuracy": 0.5, "max_far": 0.5, "fallback_policy": "fallback_to_baseline"},
                "noul": {"min_accuracy": 0.5, "max_far": 0.5, "fallback_policy": "fallback_to_baseline"},
                "score": {"min_accuracy": 0.4, "max_far": 0.5, "min_exact_agreement": 0.4, "max_mae": 0.6, "max_ece": 0.65, "min_ood_abstention": 0.5, "fallback_policy": "fallback_to_baseline"},
            }),
        })
        proc = subprocess.Popen([str(BIN), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
        base = f"http://127.0.0.1:{port}"
        try:
            ready_ok = False
            for _ in range(60):
                if proc.poll() is not None:
                    raise RuntimeError(f"alr-serve exited early ({proc.returncode}):\n{proc.stdout.read()}")
                try:
                    st, _ = http_req(base, "GET", "/ready", READER_KEY)
                    if st == 200:
                        ready_ok = True
                        break
                except Exception:
                    time.sleep(0.15)
            if not ready_ok:
                raise RuntimeError("alr-serve timed out waiting for /ready")
            # Import, validate, promote V9.4 bundle under DEFAULT strict mode
            assert http_req(base, "POST", "/v1/artifacts/import", IMPORTER_KEY, {"path": "v9_4_winner.alrka", "artifact_id": "v94-live"})[0] == 200
            assert http_req(base, "POST", "/v1/artifacts/validate", VALIDATOR_KEY, {
                "artifact_id": "v94-live",
                "evidence": {
                    "artifact_sha256": ka_sha,
                    "dataset_id": "v9_4_bilingual_score",
                    "split": "operational_eval",
                    "evaluator_id": "eval-1",
                    "evaluator_revision": "v1",
                    "counts": {"tp_or_known": 1, "fp": 0, "fn": 0, "oos_total": 1, "oos_accepted": 0},
                    "metrics": {"accuracy": 1.0, "far": 0.0, "ece": 0.0, "brier": 0.0},
                    "signature_hex": "",
                },
            })[0] == 200
            assert http_req(base, "POST", "/v1/artifacts/promote", PROMOTER_KEY, {"artifact_id": "v94-live"})[0] == 200

            # Post-fix check 1: Promoting artifact MUST NOT implicitly activate Choice, Noul, or Score!
            _, ch_post = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Why did you charge my card twice?",
                "criteria": {
                    "dup": "customer sees duplicate pending or settled card transaction charge",
                    "cancel": "cancel outgoing wire transfer before settlement",
                },
            })
            _, noul_post = http_req(base, "POST", "/v1/dynamic/noul", READER_KEY, {
                "state": "The invoice settled yesterday.",
                "proposition": "The invoice settled yesterday.",
            })
            _, score_post_unqual = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Severe fund loss or customer data breach.",
                "criteria": sev_rubric,
            })

            assert ch_post["representation_mode"] == "lexical_r0", ch_post
            assert ch_post["capability_authorized"] is False
            assert noul_post["representation_mode"] == "evidence_v87", noul_post
            assert noul_post["capability_authorized"] is False
            assert score_post_unqual["representation_mode"] == "structural_v94_fallback", score_post_unqual
            assert score_post_unqual["capability_authorized"] is False

            # Qualify & approve ONLY Score -> Score turns active, while Choice & Noul REMAIN blocked!
            st_sv, sv = http_req(base, "POST", "/v1/artifacts/capabilities/validate", VALIDATOR_KEY, {
                "artifact_sha256": ka_sha,
                "tenant": "live_v95",
                "domain": "default",
                "capability": "score",
                "task_profile": "default",
                "dataset_id": "score_ds",
                "split": "operational_eval",
                "evaluator_id": "eval-1",
                "evaluator_revision": "v1",
            })
            assert st_sv == 200 and sv["passed_policy"], sv
            st_sa, sa = http_req(base, "POST", "/v1/artifacts/capabilities/approve", PROMOTER_KEY, {
                "artifact_sha256": ka_sha,
                "capability": "score",
                "domain": "default",
                "task_profile": "default",
            })
            assert st_sa == 200 and sa["capability_state"]["authorized"], sa

            _, ch_still = http_req(base, "POST", "/v1/dynamic/choice", READER_KEY, {
                "state": "Why did you charge my card twice?",
                "criteria": {"dup": "duplicate charge", "cancel": "cancel wire"},
            })
            assert ch_still["capability_authorized"] is False
            assert ch_still["representation_mode"] == "lexical_r0"

            _, score_auth = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Severe fund loss or customer data breach.",
                "criteria": sev_rubric,
            })
            assert score_auth["capability_authorized"] is True
            assert score_auth["representation_mode"] == "semantic_alrka1_v94"

            # Post-fix check 2: `Premise:` prefix gibberish MUST abstain even on qualified semantic Score!
            _, score_pref_gib = http_req(base, "POST", "/v1/dynamic/score", READER_KEY, {
                "state": "Premise: bananas orbit galaxies on Tuesday. || Hypothesis: unrelated astronomy statement.",
                "criteria": sev_rubric,
            })
            assert score_pref_gib["abstained"] is True, score_pref_gib
            assert score_pref_gib["action_authorized"] is False

            _, status_snap = http_req(base, "GET", "/v1/artifacts/capabilities/status", READER_KEY)
        finally:
            proc.terminate()
            proc.wait(timeout=10)

        iso_report = {
            "schema": 1,
            "verified_against_binary": str(BIN),
            "default_governance_mode": "strict",
            "post_fix_live_verification": {
                "after_artifact_promote_choice_mode": ch_post["representation_mode"],
                "after_artifact_promote_choice_authorized": ch_post["capability_authorized"],
                "after_artifact_promote_noul_mode": noul_post["representation_mode"],
                "after_artifact_promote_noul_authorized": noul_post["capability_authorized"],
                "after_artifact_promote_score_mode": score_post_unqual["representation_mode"],
                "after_artifact_promote_score_authorized": score_post_unqual["capability_authorized"],
                "after_score_only_qualification": {
                    "score_mode": score_auth["representation_mode"],
                    "score_authorized": score_auth["capability_authorized"],
                    "choice_still_blocked": not ch_still["capability_authorized"],
                    "choice_mode": ch_still["representation_mode"],
                },
                "premise_prefix_gibberish_abstained": score_pref_gib["abstained"],
                "premise_prefix_gibberish_action_authorized": score_pref_gib["action_authorized"],
            },
            "mandatory_17_test_cases": [
                "01_promoting_noul_only_artifact_does_not_activate_choice",
                "02_promoting_score_only_artifact_does_not_activate_noul",
                "03_promoting_choice_noul_artifact_does_not_activate_score",
                "04_failing_choice_policy_activates_only_passing_noul_and_blocks_choice",
                "05_corrupt_or_missing_capability_eval_blocks_only_affected_capability",
                "06_capability_scoped_revocation_disables_choice_rest_and_mcp_without_disabling_noul_or_score",
                "07_domain_and_task_profile_mismatch_refuses_activation",
                "08_policy_digest_change_invalidates_prior_grant",
                "09_evaluation_dataset_digest_mutation_invalidates_authorization",
                "10_artifact_sha256_and_active_generation_change_invalidate_stale_grants",
                "11_crash_restart_recovery_preserves_exact_per_capability_state",
                "12_rest_and_mcp_catalog_and_dispatch_parity",
                "13_unauthorized_role_and_self_approval_rejected",
                "14_tampered_registry_capability_grant_triggers_fail_closed_quarantine",
                "15_cross_capability_evidence_and_signature_replay_rejected",
                "16_strong_consistency_returns_409_during_concurrent_capability_revocation",
                "17_fallback_to_baseline_vs_abstain_and_score_prefix_cross_lingual_fixes",
            ],
            "test_suite_file": "crates/alr-serving/tests/v9_5_capability_governance_tests.rs",
            "live_capability_status_snapshot": status_snap,
        }
        (ROOT / "data" / "audit" / "v9" / "v9.5-capability-isolation.json").write_text(
            json.dumps(iso_report, indent=2) + "\n", encoding="utf-8"
        )

        gov_report = {
            "schema": 1,
            "governance_model": {
                "default_mode": "strict",
                "explicit_legacy_opt_in_mode": "legacy_artifact_bundle",
                "four_distinct_states": ["supported", "evaluated", "approved", "authorized"],
                "grant_binding_tuple": [
                    "artifact_sha256",
                    "tenant",
                    "domain",
                    "capability",
                    "task_profile",
                    "policy_digest",
                    "eval_dataset_digest",
                    "evaluation_evidence",
                    "approved_operating_point",
                    "active_generation",
                    "revocation_state",
                ],
                "fallback_policies": ["fallback_to_baseline", "abstain"],
                "separate_accountability_enforced": True,
                "tamper_evident_grant_seal": "sha256+optional_hmac_sha256",
                "evidence_replay_protection": "capability_evidence_ledger_unique_digest_tuple",
            },
            "status_endpoints": {
                "rest": [
                    "GET/POST /v1/artifacts/capabilities/status",
                    "POST /v1/artifacts/capabilities/validate",
                    "POST /v1/artifacts/capabilities/approve",
                    "POST /v1/artifacts/capabilities/revoke",
                ],
                "mcp": [
                    "alr.artifacts.capabilities.status",
                    "alr.artifacts.capabilities.validate",
                    "alr.artifacts.capabilities.approve",
                    "alr.artifacts.capabilities.revoke",
                ],
            },
            "action_authorized_invariant": False,
            "verified_post_fix_live": True,
        }
        (ROOT / "data" / "audit" / "v9" / "v9.5-capability-governance.json").write_text(
            json.dumps(gov_report, indent=2) + "\n", encoding="utf-8"
        )
        print("LIVE P0 VERIFICATION SUCCEEDED: Choice/Noul isolated & Premise-prefix bypass abstained cleanly.")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
