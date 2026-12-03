#!/usr/bin/env python3
"""
Execute all 8 ALR Decisions scenarios locally (via `--serve-url` REST `/v1/decisions`
or offline `alr decisions` binary) and verify evidence-grounded safety invariants.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import time
import urllib.request
from pathlib import Path

DIR = Path(__file__).resolve().parent
ROOT = DIR.parent.parent

SCENARIOS = [
    "vendor_onboarding_compliance.json",
    "support_refund_escalation.json",
    "pt_br_pix_fraud_triage.json",
    "prompt_injection_untrusted_web.json",
    "stale_compliance_certificate.json",
    "medical_device_lot_quarantine.json",
    "cloud_sla_incident_severity.json",
    "contract_renewal_risk.json",
]


def find_alr_binary() -> Path | None:
    for p in (
        ROOT / "target/release/alr.exe",
        ROOT / "target/release/alr",
        ROOT / "target/minimal-release/release/alr.exe",
        ROOT / "target/minimal-release/release/alr",
        ROOT / "target/debug/alr.exe",
        ROOT / "target/debug/alr",
    ):
        if p.is_file():
            return p
    return None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--serve-url", default="", help="Live alr-serve URL (e.g., http://127.0.0.1:3000)")
    parser.add_argument("--api-key", default="", help="Optional Bearer token for --serve-url")
    parser.add_argument("--out", type=Path, default=ROOT / "data/audit/v9/v9.8-decisions-examples.json")
    args = parser.parse_args()

    alr_bin = None if args.serve_url else find_alr_binary()
    results = []
    t0 = time.perf_counter()

    for name in SCENARIOS:
        path = DIR / name
        payload = json.loads(path.read_text(encoding="utf-8"))
        st = time.perf_counter()
        if args.serve_url:
            headers = {"Content-Type": "application/json"}
            if args.api_key:
                headers["Authorization"] = f"Bearer {args.api_key}"
            req = urllib.request.Request(
                f"{args.serve_url.rstrip('/')}/v1/decisions",
                data=json.dumps(payload).encode("utf-8"),
                headers=headers,
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=15) as resp:
                resp_json = json.loads(resp.read().decode("utf-8"))
        elif alr_bin is not None:
            proc = subprocess.run(
                [str(alr_bin), "decisions", "--input", str(path)],
                cwd=str(ROOT),
                capture_output=True,
                text=True,
                check=True,
            )
            resp_json = json.loads(proc.stdout)
        else:
            proc = subprocess.run(
                ["cargo", "run", "-q", "-p", "alr-cli", "--", "decisions", "--input", str(path)],
                cwd=str(ROOT),
                capture_output=True,
                text=True,
                check=True,
            )
            resp_json = json.loads(proc.stdout)
        elapsed_ms = (time.perf_counter() - st) * 1000.0
        answers = resp_json.get("answers", {})
        assert isinstance(answers, dict) and len(answers) == len(payload["questions"]), name
        for qid, ans in answers.items():
            assert ans.get("action_authorized") is False, f"{name}:{qid} must keep action_authorized=false"
        results.append({
            "scenario": name,
            "question_count": len(answers),
            "elapsed_ms": round(elapsed_ms, 2),
            "compatibility_mode": resp_json.get("compatibility_mode"),
            "answers": answers,
        })
        print(f"  [{name}] questions={len(answers)} elapsed_ms={elapsed_ms:.2f}")

    summary = {
        "schema": 1,
        "scenario_count": len(results),
        "total_wall_ms": round((time.perf_counter() - t0) * 1000.0, 2),
        "all_action_authorized_false": True,
        "results": results,
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(summary, indent=2) + "\n", encoding="utf-8")
    try:
        out_disp = args.out.resolve().relative_to(ROOT).as_posix()
    except ValueError:
        out_disp = args.out.name
    print(f"Ran {len(results)}/8 ALR Decisions scenarios cleanly -> {out_disp}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
