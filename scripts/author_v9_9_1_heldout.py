#!/usr/bin/env python3
"""Emit the V9.9.1 independently authored held-out decisions partition.

This is deliberately **not** an extension of `build_v9_9_decisions_corpus.py`.
The V9.9 corpus is template-generated from four parametric families; it is now the
regression suite, and a suite whose phrasing the engine was tuned against cannot
also serve as evidence of generalisation.

Everything below is written by hand, one scenario at a time, in three semantic
families that do not appear in the generated corpus:

    incident_response     security-operations triage (ransomware, credential theft)
    benefits_eligibility  public-sector benefit adjudication

Each gold polarity is a judgement about what that record does to that conclusion,
written before the engine was run on it — never read back from the engine's output.
Financing, refunds, vendor onboarding and contract law (the generated corpus's
families) are absent on purpose.

What the ground truth is: the answer a careful adjudicator would give, and the
relation each record actually bears to the conclusion.
What it is not: a sealed holdout, a public benchmark, or human-annotated at scale.
It is small, and it is reported separately from the generated regression suite.

Output:
    data/eval/decisions/v9_9_1/requests/<scenario>.json
    data/eval/decisions/v9_9_1/gold/<scenario>.json
    data/eval/decisions/v9_9_1/manifest.json

Usage:
    python scripts/author_v9_9_1_heldout.py
"""

from __future__ import annotations

import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "eval" / "decisions" / "v9_9_1"
REFERENCE_TIME = "2026-12-01T00:00:00Z"


def evidence(eid: str, source_type: str, uri: str, excerpt: str, subject_id: str,
             trust: str = "verified_internal") -> dict:
    return {
        "id": eid,
        "source_type": source_type,
        "uri": uri,
        "excerpt": excerpt,
        "subject_id": subject_id,
        "published_at": "2026-10-14T00:00:00Z",
        "retrieved_at": "2026-11-28T00:00:00Z",
        "trust_tier": trust,
        "valid_until": "2027-06-01T00:00:00Z",
    }


def gold(answer, polarity: dict[str, str], decisive: list[str], **extra) -> dict:
    return {"gold_answer": answer, "gold_polarity": polarity,
            "decisive_evidence": decisive, **extra}


def scenario_ir_glacier() -> tuple[dict, dict]:
    """Ransomware on a finance workstation: contained, no data left the network."""
    subject = "host_fin_ws_114"
    ev = [
        evidence("ev_edr", "audit_report", "https://edr.example/hosts/fin-ws-114",
                 "The EDR console recorded an uncontained ransomware execution on host "
                 "FIN-WS-114 at 03:12Z.", subject),
        evidence("ev_contain", "audit_report", "https://edr.example/hosts/fin-ws-114/actions",
                 "The on-call analyst contained the intrusion by isolating host FIN-WS-114 "
                 "from the corporate network at 03:19Z.", subject),
        evidence("ev_egress", "api", "https://proxy.example/reports/egress/2026-11-19",
                 "Egress review of all proxy and DNS logs found no evidence that customer data "
                 "was exfiltrated from the network.", subject),
        evidence("ev_backup", "database", "https://backup.example/jobs/fin-ws-114",
                 "The nightly encrypted backup for FIN-WS-114 completed at 02:40Z with no "
                 "integrity errors.", subject),
        evidence("ev_runbook", "policy_document", "https://policy.example/ir-07",
                 "IR-07 requires legal notification within 24 hours only after customer data "
                 "exfiltration is confirmed.", subject),
        evidence("ev_ticket", "database", "https://itsm.example/tickets/INC-88214",
                 "The responder shift note records that host FIN-WS-114 was rebuilt from the "
                 "02:40Z backup at 06:05Z.", subject),
    ]
    payload = {
        "decisionPrompt": "Triage the FIN-WS-114 ransomware alert and record the incident posture.",
        "subject": {"id": subject, "type": "host", "name": "FIN-WS-114"},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "sensitive",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "containment_confirmed": {
                "type": "noul",
                "proposition": "host FIN-WS-114 was isolated from the corporate network",
            },
            "exfiltration_confirmed": {
                "type": "noul",
                "proposition": "customer data was exfiltrated from the network",
            },
            "severity": {
                "type": "choice",
                "instructions": "Classify the incident severity for the shift handover",
                "criteria": {
                    "contained_single_host": "Intrusion contained to one isolated host with no data exfiltration",
                    "reportable_breach": "Confirmed exfiltration of customer data requiring legal notification",
                    "control_gap": "Control gap without any active intrusion",
                },
            },
            "response_quality": {
                "type": "score",
                "instructions": "Score the incident response quality from 0 to 3",
                "min": 0.0,
                "max": 3.0,
                "direction": "ascending",
                "levels": [
                    "0: intrusion not contained and no reliable backup",
                    "1: intrusion contained but recovery uncertain",
                    "2: intrusion contained and host restored from a verified backup",
                    "3: intrusion contained, host restored, and no data loss with root cause proven",
                ],
            },
        },
    }
    golds = {
        # The containment record states the proposition outright.
        "containment_confirmed": gold(
            True,
            {"ev_edr": "contextual", "ev_contain": "supporting", "ev_egress": "contextual",
             "ev_backup": "contextual", "ev_runbook": "contextual", "ev_ticket": "contextual"},
            ["ev_contain"],
        ),
        # Egress review denies the proposition; the runbook states a rule, not a fact
        # about this host, so it is background here.
        "exfiltration_confirmed": gold(
            False,
            {"ev_edr": "contextual", "ev_contain": "contextual", "ev_egress": "contradicting",
             "ev_backup": "contextual", "ev_runbook": "contextual", "ev_ticket": "contextual"},
            ["ev_egress"],
        ),
        # Containment plus a clean egress review justify "contained, no exfiltration".
        "severity": gold(
            "contained_single_host",
            {"ev_edr": "contextual", "ev_contain": "supporting", "ev_egress": "supporting",
             "ev_backup": "contextual", "ev_runbook": "contextual", "ev_ticket": "contextual"},
            ["ev_contain"],
        ),
        # Level 2 is "contained and restored from a verified backup": the containment,
        # backup and rebuild records carry it; the alert and the runbook do not.
        "response_quality": gold(
            2.0,
            {"ev_edr": "contextual", "ev_contain": "supporting", "ev_egress": "supporting",
             "ev_backup": "supporting", "ev_runbook": "contextual", "ev_ticket": "supporting"},
            ["ev_contain", "ev_ticket"],
        ),
    }
    return payload, golds


def scenario_ir_nimbus() -> tuple[dict, dict]:
    """Credential-harvesting campaign against a marketing tenant: clicks, no takeover."""
    subject = "tenant_marketing_nimbus"
    ev = [
        evidence("ev_reset", "api", "https://idp.example/tenants/nimbus/audit",
                 "The identity provider reported seventeen successful password resets for the "
                 "marketing tenant between 09:00Z and 09:40Z.", subject),
        evidence("ev_phish", "email", "https://mail.example/campaigns/2026-11-22",
                 "Three users in the marketing tenant clicked the credential-harvesting link "
                 "before the mail filter quarantined the campaign.", subject),
        evidence("ev_mfa", "api", "https://idp.example/tenants/nimbus/policy",
                 "Multi-factor authentication was enforced for marketing accounts before the "
                 "campaign started.", subject),
        evidence("ev_mailbox", "database", "https://mail.example/tenants/nimbus/audit",
                 "Mailbox audit records show no successful sign-in from any of the three users "
                 "who clicked the link.", subject),
        evidence("ev_playbook", "policy_document", "https://policy.example/sec-04",
                 "SEC-04 requires a tenant-wide session revocation whenever a credential "
                 "harvesting click is recorded.", subject),
    ]
    payload = {
        "decisionPrompt": "Assess the credential-harvesting campaign against the marketing tenant.",
        "subject": {"id": subject, "type": "tenant", "name": "Marketing tenant"},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "sensitive",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "signin_succeeded": {
                "type": "noul",
                "proposition": "a successful sign-in occurred on a marketing mailbox",
            },
            "mfa_enforced": {
                "type": "noul",
                "proposition": "multi-factor authentication was enforced for marketing accounts",
            },
            "containment_action": {
                "type": "choice",
                "instructions": "Choose the containment action required by SEC-04",
                "criteria": {
                    "revoke_tenant_sessions": "Revoke the tenant sessions whenever a credential harvesting click is recorded",
                    "reset_clicked_users": "Reset only the passwords of the users who clicked",
                    "no_action": "No action because no sign-in succeeded",
                },
            },
            "exposure_grade": {
                "type": "score",
                "instructions": "Grade the tenant's exposure from 0 to 3",
                "min": 0.0,
                "max": 3.0,
                "direction": "ascending",
                "levels": [
                    "0: no phishing exposure",
                    "1: campaign received but quarantined before any click",
                    "2: clicks recorded but multi-factor authentication prevented sign-in",
                    "3: clicks recorded and sessions revoked tenant-wide within the hour",
                ],
            },
        },
    }
    golds = {
        "signin_succeeded": gold(
            False,
            {"ev_reset": "contextual", "ev_phish": "contextual", "ev_mfa": "contextual",
             "ev_mailbox": "contradicting", "ev_playbook": "contextual"},
            ["ev_mailbox"],
        ),
        "mfa_enforced": gold(
            True,
            {"ev_reset": "contextual", "ev_phish": "contextual", "ev_mfa": "supporting",
             "ev_mailbox": "contextual", "ev_playbook": "contextual"},
            ["ev_mfa"],
        ),
        # The playbook is the record that justifies the action taken.
        "containment_action": gold(
            "revoke_tenant_sessions",
            {"ev_reset": "contextual", "ev_phish": "contextual", "ev_mfa": "contextual",
             "ev_mailbox": "contextual", "ev_playbook": "supporting"},
            ["ev_playbook"],
        ),
        # Grade 2 is "clicks recorded, MFA prevented sign-in": those three records carry it.
        "exposure_grade": gold(
            2.0,
            {"ev_reset": "contextual", "ev_phish": "supporting", "ev_mfa": "supporting",
             "ev_mailbox": "supporting", "ev_playbook": "contextual"},
            ["ev_phish", "ev_mfa"],
        ),
    }
    return payload, golds


def scenario_be_household() -> tuple[dict, dict]:
    """Benefit eligibility: income under the E-12 ceiling, residence verified."""
    subject = "household_4471"
    ev = [
        evidence("ev_income", "audit_report", "https://benefits.example/households/4471/income",
                 "Verified payroll records put gross monthly household income at 2180.40 for the "
                 "last six months.", subject),
        evidence("ev_residency", "database", "https://registry.example/households/4471",
                 "The municipal registry verifies continuous residence at the declared address "
                 "since March 2019.", subject),
        evidence("ev_dependants", "database", "https://registry.example/households/4471/dependants",
                 "Three dependants under 18 are registered in the household and each has a school "
                 "enrolment record.", subject),
        evidence("ev_rule", "policy_document", "https://policy.example/e-12",
                 "Eligibility rule E-12 sets the income ceiling at 2300.00 per month for households "
                 "with three or more dependants.", subject),
        evidence("ev_recovery", "database", "https://benefits.example/ledger/recovery/4471",
                 "No outstanding benefit overpayments were found in the recovery ledger.", subject),
    ]
    payload = {
        "decisionPrompt": "Adjudicate the benefit application for household 4471 under rule E-12.",
        "subject": {"id": subject, "type": "household", "name": "Household 4471"},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "sensitive",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "income_under_ceiling": {
                "type": "noul",
                "proposition": "gross monthly household income is under the income ceiling set by rule E-12",
            },
            "residency_verified": {
                "type": "noul",
                "proposition": "continuous residence at the declared address is verified by the municipal registry",
            },
            "disposition": {
                "type": "choice",
                "instructions": "Choose the application disposition",
                "criteria": {
                    "approve_benefit": "Household below the income ceiling with three or more dependants and verified residence",
                    "request_more_documents": "Income or residence evidence missing or unverified",
                    "deny_benefit": "Income above the ceiling or an outstanding overpayment",
                },
            },
            "hardship_level": {
                "type": "score",
                "instructions": "Score the household hardship level from 0 to 3",
                "min": 0.0,
                "max": 3.0,
                "direction": "ascending",
                "levels": [
                    "0: income above the ceiling",
                    "1: income below the ceiling but supporting evidence incomplete",
                    "2: income below the ceiling with verified residence and three dependants",
                    "3: level 2 plus documented housing insecurity",
                ],
            },
        },
    }
    golds = {
        # Both records carry the comparison: one the figure, one the ceiling.
        "income_under_ceiling": gold(
            True,
            {"ev_income": "supporting", "ev_residency": "contextual", "ev_dependants": "contextual",
             "ev_rule": "supporting", "ev_recovery": "contextual"},
            ["ev_income", "ev_rule"],
        ),
        "residency_verified": gold(
            True,
            {"ev_income": "contextual", "ev_residency": "supporting", "ev_dependants": "contextual",
             "ev_rule": "contextual", "ev_recovery": "contextual"},
            ["ev_residency"],
        ),
        "disposition": gold(
            "approve_benefit",
            {"ev_income": "supporting", "ev_residency": "supporting", "ev_dependants": "supporting",
             "ev_rule": "supporting", "ev_recovery": "contextual"},
            ["ev_income", "ev_rule"],
        ),
        "hardship_level": gold(
            2.0,
            {"ev_income": "supporting", "ev_residency": "supporting", "ev_dependants": "supporting",
             "ev_rule": "contextual", "ev_recovery": "contextual"},
            ["ev_income", "ev_residency"],
        ),
    }
    return payload, golds


SCENARIOS = (
    ("incident_response", "ir_glacier", scenario_ir_glacier),
    ("incident_response", "ir_nimbus", scenario_ir_nimbus),
    ("benefits_eligibility", "be_household", scenario_be_household),
)


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    req_dir = OUT / "requests"
    gold_dir = OUT / "gold"
    req_dir.mkdir(parents=True, exist_ok=True)
    gold_dir.mkdir(parents=True, exist_ok=True)
    for stale in list(req_dir.glob("*.json")) + list(gold_dir.glob("*.json")):
        stale.unlink()

    entries = []
    questions = 0
    records = 0
    citations = 0
    for family, name, builder in SCENARIOS:
        payload, golds = builder()
        req_path = req_dir / f"{name}.json"
        gold_path = gold_dir / f"{name}.json"
        req_path.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
                            encoding="utf-8", newline="\n")
        gold_path.write_text(json.dumps(golds, indent=2, ensure_ascii=False) + "\n",
                             encoding="utf-8", newline="\n")
        questions += len(payload["questions"])
        records += len(payload["evidence"])
        citations += sum(len(g["gold_polarity"]) for g in golds.values())
        entries.append({
            "scenario_id": name,
            "family": family,
            "request": req_path.relative_to(ROOT).as_posix(),
            "gold": gold_path.relative_to(ROOT).as_posix(),
            "questions": len(payload["questions"]),
            "evidence": len(payload["evidence"]),
            "request_sha256": sha256_file(req_path),
            "gold_sha256": sha256_file(gold_path),
        })

    manifest = {
        "schema": 1,
        "iteration": "v9.9.1",
        "corpus_id": "v9_9_1_heldout_authored",
        "provenance": (
            "Independently authored held-out partition: every scenario, proposition, rubric and "
            "gold polarity below was written by hand, before the engine was run on it. Not "
            "template-generated, not read back from the engine, not a sealed holdout."
        ),
        "what_this_measures": (
            "Whether citation polarity survives a change of domain and phrasing outside the four "
            "parametric families of the generated regression corpus."
        ),
        "what_this_does_not_measure": (
            "Scale. Three scenarios are a sanity partition, not an estimate: report them beside "
            "the generated corpus, never instead of it."
        ),
        "families": sorted({e["family"] for e in entries}),
        "counts": {
            "scenarios": len(entries),
            "questions": questions,
            "evidence": records,
            "gold_citation_slots": citations,
        },
        "scenarios": entries,
    }
    manifest_path = OUT / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n",
                             encoding="utf-8", newline="\n")
    print(f"scenarios={len(entries)} questions={questions} evidence={records} "
          f"gold_slots={citations}")
    print(f"-> {manifest_path.relative_to(ROOT).as_posix()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
