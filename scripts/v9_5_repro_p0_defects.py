"""V9.5 Phase A Pre-Fix Live Defect Reproduction against unmodified `target/release/alr-serve.exe`.

Reproduces BEFORE architectural fixes:
1. Implicit unqualified Choice activation when promoting frozen `v9_4_winner.alrka` (which
   bundled `Capability::Choice`, `Noul`, `Score`, `OpenWorld`, `SemanticRepresentation`
   even though `v9.4-promotion-verdict.json` rejected OpenWorld Choice).
2. Arbitrary `Premise: ` prefix and `is_cross_lingual_pair` token exceptions in Score allowing
   unrelated / gibberish inputs to bypass `p_sup < abstention_threshold`.
"""

import hashlib
import json
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def http_json(method: str, url: str, key: str, payload=None):
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Authorization", f"Bearer {key}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return resp.status, json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as he:
        raw = he.read().decode("utf-8", errors="replace")
        try:
            return he.code, json.loads(raw)
        except Exception:
            return he.code, {"raw": raw}


def main():
    exe = Path("target/release/alr-serve.exe")
    ka94 = Path("models/frozen/v9.4/candidates/v9_4_winner.alrka")
    assert exe.is_file(), f"missing {exe}"
    assert ka94.is_file(), f"missing {ka94}"

    tmp = Path(tempfile.mkdtemp(prefix="alr-v95-repro-"))
    data_dir = tmp / "data"
    eval_path = tmp / "eval.jsonl"
    inbox = data_dir / "artifacts" / "inbox"
    inbox.mkdir(parents=True, exist_ok=True)
    (inbox / "v9_4_winner.alrka").write_bytes(ka94.read_bytes())

    lines = []
    for _ in range(60):
        lines.append(json.dumps({"text": "duplicate charge", "label": "in_scope", "is_oos": False}))
    for _ in range(60):
        lines.append(json.dumps({"text": "refund missing", "label": "alt_scope", "is_oos": False}))
    for i in range(60):
        lines.append(json.dumps({"text": f"weather forecast query {i}", "label": "oos", "is_oos": True}))
    eval_bytes = ("\n".join(lines) + "\n").encode("utf-8")
    eval_path.write_bytes(eval_bytes)
    eval_sha = hashlib.sha256(eval_bytes).hexdigest()

    port = free_port()
    importer_key = "v95-repro-importer-key-2026"
    validator_key = "v95-repro-validator-key-2026"
    promoter_key = "v95-repro-promoter-key-2026"
    reader_key = "v95-repro-reader-key-2026"
    principals = tmp / "principals.json"
    principals.write_text(
        json.dumps([
            {"actor": "importer", "tenant": "default", "api_key": importer_key, "permissions": ["infer", "admin"]},
            {"actor": "validator", "tenant": "default", "api_key": validator_key, "permissions": ["infer", "validate"]},
            {"actor": "promoter", "tenant": "default", "api_key": promoter_key, "permissions": ["infer", "promote"]},
            {"actor": "reader", "tenant": "default", "api_key": reader_key, "permissions": ["infer"]},
        ]),
        encoding="utf-8",
    )

    import os
    env = os.environ.copy()
    env.update({
        "ALR_BIND_HOST": "127.0.0.1",
        "ALR_PORT": str(port),
        "ALR_DATA_DIR": str(data_dir),
        "ALR_PRINCIPALS": str(principals),
        "ALR_ARTIFACT_PROFILE": "open_world",
        "ALR_EVALUATION_DATASETS": json.dumps([{
            "dataset_id": "v9_4_bilingual_score",
            "path": str(eval_path),
            "sha256": eval_sha,
            "split": "operational_eval",
        }]),
        "ALR_CALIBRATION": "off",
        "ALR_ARTIFACT_MIN_ACCURACY": "0.50",
        "ALR_ARTIFACT_MAX_FAR": "0.50",
    })

    base = f"http://127.0.0.1:{port}"
    proc = subprocess.Popen([str(exe), "serve"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        for _ in range(100):
            try:
                st, r = http_json("GET", f"{base}/ready", reader_key)
                if st == 200 and r.get("status") == "ready":
                    break
            except Exception:
                pass
            time.sleep(0.1)

        choice_req = {
            "state": "Duplicate card charge debit appeared on my checkout.",
            "criteria": {
                "dup_charge": "Duplicate card charge debit",
                "cancel_wire": "Cancel bank wire transfer",
                "login_lock": "Portal login lockout issue",
            },
        }
        st_pre, pre_ch = http_json("POST", f"{base}/v1/dynamic/choice", reader_key, choice_req)
        assert st_pre == 200

        # Import, validate, promote v9_4_winner.alrka (without Choice qualification approval!)
        for ep, k, p in [
            ("/v1/artifacts/import", importer_key, {"path": "v9_4_winner.alrka", "artifact_id": "v9_4_winner"}),
            ("/v1/artifacts/validate", validator_key, {"artifact_id": "v9_4_winner"}),
            ("/v1/artifacts/promote", promoter_key, {"artifact_id": "v9_4_winner"}),
        ]:
            st_p, bp = http_json("POST", f"{base}{ep}", k, p)
            assert st_p == 200, f"{ep} failed: {st_p} {bp}"

        st_post, post_ch = http_json("POST", f"{base}/v1/dynamic/choice", reader_key, choice_req)
        assert st_post == 200

        # Test Score prefix bypass defect adversarially
        rubric_0_4 = {
            "rubric_id": "incident_sev_0_4",
            "direction": "ascending",
            "min": 0.0,
            "max": 4.0,
            "levels": [
                "compliant: normal operation without customer impact",
                "watch: minor cosmetic glitch resolved cleanly",
                "deviation: intermittent checkout lag requiring retry",
                "outage: major outage blocking orders",
                "critical: data breach and unauthorized fund loss",
            ],
        }
        _, adv_plain = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {
            "state": "bananas orbit galaxies on Tuesday.", "criteria": rubric_0_4
        })
        _, adv_prefix = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {
            "state": "Premise: bananas orbit galaxies on Tuesday || Hypothesis: unrelated astronomy", "criteria": rubric_0_4
        })
        _, adv_pt_word = http_json("POST", f"{base}/v1/dynamic/score", reader_key, {
            "state": "bananas orbit galaxies nao para com Tuesday.", "criteria": rubric_0_4
        })

        repro = {
            "pre_promotion_choice_mode": pre_ch.get("representation_mode"),
            "post_promotion_choice_mode": post_ch.get("representation_mode"),
            "post_promotion_choice_reason": post_ch.get("reason"),
            "unqualified_choice_implicitly_activated": post_ch.get("representation_mode") == "semantic_alrka1",
            "score_adv_plain": {"abstained": adv_plain.get("abstained"), "evidence_strength": adv_plain.get("evidence_strength"), "score": adv_plain.get("score")},
            "score_adv_premise_prefix": {"abstained": adv_prefix.get("abstained"), "evidence_strength": adv_prefix.get("evidence_strength"), "score": adv_prefix.get("score")},
            "score_adv_accidental_pt_word": {"abstained": adv_pt_word.get("abstained"), "evidence_strength": adv_pt_word.get("evidence_strength"), "score": adv_pt_word.get("score")},
        }
        print(json.dumps(repro, indent=2))
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except Exception:
            proc.kill()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
