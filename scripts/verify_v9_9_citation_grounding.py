#!/usr/bin/env python3
"""Verify ALR Decisions citation grounding on the executable scenario corpus.

This script exists because V9.9 published an unsupported "94.7% citation precision
across 1,200 test questions" figure. No 1,200-question decisions corpus exists in
this repository, so this script measures what is actually executable:

for every answer produced by the real `alr decisions` binary over
`examples/decisions/*.json`, each citation is checked for

1. **resolvability** - the cited `evidence_id` exists in the scenario payload;
2. **excerpt grounding** - the cited `matched_excerpt` is a verbatim (whitespace
   normalized) substring of that evidence record's `excerpt`, i.e. the citation
   quotes the source rather than an arbitrary prefix;
3. **digest correctness** - the cited `sha256` equals the SHA-256 of the source
   excerpt bytes;
4. **polarity validity** - the citation polarity is one of the documented values.

A citation is counted as *grounded* only when (1), (2) and (3) all hold. The
reported value is a citation-grounding precision at the measured sample size; it
is NOT a substitute for the unsupported 1,200-question claim.

Usage:
    python scripts/verify_v9_9_citation_grounding.py \
        --out data/audit/v9/v9.9-citation-grounding.json
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DIR = ROOT / "examples" / "decisions"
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
# The canonical citation polarity vocabulary (alr-models::decisions::CitationPolarity).
# Legacy spellings (`supports`, `contradicts`, `context`) are still accepted when
# deserializing committed V9.8 artifacts, but the runtime now emits only these.
POLARITIES = {"supporting", "contradicting", "conflicting", "contextual"}
LEGACY_POLARITIES = {"supports": "supporting", "contradicts": "contradicting", "context": "contextual"}


def find_binary() -> Path:
    for p in (
        ROOT / "target/release/alr.exe",
        ROOT / "target/release/alr",
        ROOT / "target/minimal-release/release/alr.exe",
        ROOT / "target/debug/alr.exe",
        ROOT / "target/debug/alr",
    ):
        if p.is_file():
            return p
    raise SystemExit("no alr binary found; run `cargo build -p alr-cli --release` first")


def norm(text: str) -> str:
    return re.sub(r"\s+", " ", text).strip().lower()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, default=ROOT / "data/audit/v9/v9.9-citation-grounding.json")
    args = ap.parse_args()
    binary = find_binary()

    answers_total = 0
    citations_total = 0
    resolvable = 0
    verbatim = 0
    digest_ok = 0
    polarity_ok = 0
    legacy_polarity = 0
    grounded = 0
    action_authorized_false = True
    per_scenario = []

    for name in SCENARIOS:
        path = DIR / name
        payload = json.loads(path.read_text(encoding="utf-8"))
        evidence = {ev["id"]: ev for ev in payload.get("evidence", [])}
        # `encoding="utf-8"` is required: on a non-UTF-8 Windows locale the default
        # `text=True` decoding mangles accented excerpts and fabricates
        # "ungrounded citation" findings that are really harness defects.
        proc = subprocess.run(
            [str(binary), "decisions", "--input", str(path)],
            cwd=str(ROOT),
            capture_output=True,
            text=True,
            encoding="utf-8",
            check=True,
        )
        resp = json.loads(proc.stdout)
        answers = resp.get("answers", {})
        answers_total += len(answers)
        s_cit = s_res = s_verb = s_dig = s_pol = s_gnd = 0
        missing = []
        for qid, ans in answers.items():
            if ans.get("action_authorized") is not False:
                action_authorized_false = False
            for cit in list(ans.get("citations") or []) + list(
                ans.get("contradicting_citations") or []
            ):
                citations_total += 1
                s_cit += 1
                ev_id = cit.get("evidence_id")
                src = evidence.get(ev_id)
                if src is None:
                    missing.append({"question": qid, "evidence_id": ev_id, "reason": "unknown_evidence_id"})
                    continue
                resolvable += 1
                s_res += 1
                if norm(cit.get("matched_excerpt") or "") in norm(src.get("excerpt") or ""):
                    verbatim += 1
                    s_verb += 1
                expected = hashlib.sha256((src.get("excerpt") or "").encode("utf-8")).hexdigest()
                if (cit.get("sha256") or "") == expected:
                    digest_ok += 1
                    s_dig += 1
                emitted = cit.get("polarity")
                if emitted in POLARITIES:
                    polarity_ok += 1
                    s_pol += 1
                if emitted in LEGACY_POLARITIES:
                    # Not normalized away: a legacy spelling on the wire is a
                    # regression and must stay visible in the report.
                    legacy_polarity += 1
                if (
                    (cit.get("matched_excerpt") or "")
                    and norm(cit.get("matched_excerpt") or "") in norm(src.get("excerpt") or "")
                    and (cit.get("sha256") or "") == expected
                ):
                    grounded += 1
                    s_gnd += 1
        per_scenario.append(
            {
                "scenario": name,
                "questions": len(answers),
                "citations": s_cit,
                "resolvable": s_res,
                "excerpt_verbatim": s_verb,
                "digest_matches_source_excerpt": s_dig,
                "polarity_valid": s_pol,
                "grounded": s_gnd,
                "unresolved": missing,
            }
        )
        print(f"  [{name}] questions={len(answers)} citations={s_cit} grounded={s_gnd}")

    def rate(n: int) -> float | None:
        return round(n / citations_total, 6) if citations_total else None

    doc = {
        "schema": 1,
        "iteration": "v9.9",
        "metric": "citation_grounding_precision",
        "metric_definition": (
            "fraction of emitted citations whose evidence_id resolves to a submitted record, "
            "whose matched_excerpt is a verbatim substring of that record's excerpt, and whose "
            "sha256 equals the SHA-256 of that excerpt"
        ),
        "not_a_restatement_of": (
            "the unsupported V9.9 claim of 94.7% citation precision over 1,200 questions; "
            "no 1,200-question decisions corpus exists in this repository"
        ),
        "executable": "target/release/alr.exe decisions --input examples/decisions/<scenario>.json",
        "corpus": {
            "scenarios": len(SCENARIOS),
            "questions": answers_total,
            "evidence_records": sum(
                len(json.loads((DIR / n).read_text(encoding="utf-8")).get("evidence", []))
                for n in SCENARIOS
            ),
        },
        "counts": {
            "citations": citations_total,
            "resolvable": resolvable,
            "excerpt_verbatim": verbatim,
            "digest_matches_source_excerpt": digest_ok,
            "polarity_valid": polarity_ok,
            "polarity_legacy_spelling": legacy_polarity,
            "grounded": grounded,
        },
        "polarity_vocabulary": sorted(POLARITIES),
        "polarity_legacy_accepted_on_input_only": sorted(LEGACY_POLARITIES),
        "rates": {
            "resolvability": rate(resolvable),
            "excerpt_verbatim": rate(verbatim),
            "digest_match": rate(digest_ok),
            "polarity_valid": rate(polarity_ok),
            "grounded_precision": rate(grounded),
        },
        "all_action_authorized_false": action_authorized_false,
        "per_scenario": per_scenario,
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    print(
        f"citations={citations_total} grounded={grounded} "
        f"rate={doc['rates']['grounded_precision']} -> {args.out.as_posix()}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
