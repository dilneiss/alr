#!/usr/bin/env python3
"""Build a synthetic ALR Decisions corpus large enough to measure citation precision.

The shipped corpus is eight scenarios / 21 questions, which cannot support any
precision estimate. This script generates a larger corpus from structured facts so
that every evidence record carries an *explicit, constructed* ground-truth
polarity relative to the question's intended answer.

What the ground truth is and is not:

* It is **constructed from the fact bundle**, not read back from the engine. A
  record that asserts proposition P is `supporting` for question P, `contradicting`
  for question ¬P, and `contextual` when it says nothing about P.
* It is **template-generated**, not human-annotated and not a public benchmark.
  Agreement with it measures whether the runtime's citation semantics match the
  intended semantics; it is not evidence about real-world annotation quality.

Output:
    data/eval/decisions/v9_9/requests/<scenario>.json   (request payload)
    data/eval/decisions/v9_9/gold/<scenario>.json       (per-question ground truth)
    data/audit/v9/v9.9-decisions-corpus.json            (manifest, counts, hashes)

Usage:
    python scripts/build_v9_9_decisions_corpus.py
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "data" / "eval" / "decisions" / "v9_9"
AUDIT = ROOT / "data" / "audit" / "v9"

REFERENCE_TIME = "2026-12-01T00:00:00Z"


def evidence(eid: str, source_type: str, uri: str, excerpt: str, subject_id: str,
             trust: str = "verified_internal", valid_until: str | None = "2027-06-01T00:00:00Z") -> dict:
    item = {
        "id": eid,
        "source_type": source_type,
        "uri": uri,
        "excerpt": excerpt,
        "subject_id": subject_id,
        "published_at": "2026-09-01T00:00:00Z",
        "retrieved_at": "2026-11-20T00:00:00Z",
        "trust_tier": trust,
    }
    if valid_until:
        item["valid_until"] = valid_until
    return item


def gold_question(answer, polarity: dict[str, str], decisive: list[str], **extra) -> dict:
    out = {"gold_answer": answer, "gold_polarity": polarity, "decisive_evidence": decisive}
    out.update(extra)
    return out


# --------------------------------------------------------------------------- #
# Domain families. Each returns (request_payload, gold) for one instance.
# --------------------------------------------------------------------------- #

def vendor_family(idx: int) -> tuple[dict, dict]:
    name = f"Vendor {chr(65 + idx % 26)}{idx}"
    subject = f"vendor_{idx}"
    soc2 = idx % 2 == 0          # true  -> certifications valid
    dpa = idx % 3 != 0           # true  -> DPA executed
    sanctions_clear = idx % 4 != 1

    ev = [
        evidence(
            "ev_attestation", "audit_report", f"https://trust.example/{subject}/soc2.pdf",
            (
                f"{name} holds active SOC 2 Type II certification with zero open critical exceptions."
                if soc2
                else f"{name} SOC 2 Type II certification expired and is no longer active."
            ),
            subject,
        ),
        evidence(
            "ev_dpa", "policy_document", f"https://legal.example/{subject}/dpa",
            (
                f"A GDPR Data Processing Addendum is fully executed and signed by {name}."
                if dpa
                else f"No GDPR Data Processing Addendum has been executed by {name}."
            ),
            subject,
        ),
        evidence(
            "ev_screening", "api", f"https://screening.example/{subject}/result",
            (
                f"Sanctions and adverse-media screening returned no matches for {name}."
                if sanctions_clear
                else f"Sanctions screening returned a confirmed match for {name}."
            ),
            subject,
        ),
        evidence(
            "ev_history", "database", f"https://crm.example/{subject}",
            f"{name} was onboarded in 2021 and has two active contracts.", subject,
        ),
        evidence(
            "ev_policy", "policy_document", "https://policy.example/vendor-onboarding",
            "Section 4.2 requires rejection when sanctions screening returns a match, and manual review when certifications are missing.",
            subject,
        ),
    ]
    decision = "reject_vendor" if not sanctions_clear else ("approve_vendor" if (soc2 and dpa) else "manual_security_review")
    level = 0 if not sanctions_clear else (3 if (soc2 and dpa) else 2)

    payload = {
        "decisionPrompt": f"Evaluate {name} onboarding eligibility from submitted compliance artifacts.",
        "subject": {"id": subject, "type": "vendor", "name": name},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "sensitive",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "certification_active": {
                "type": "noul",
                "proposition": f"{name} holds active SOC 2 Type II certification",
            },
            "dpa_executed": {
                "type": "noul",
                "proposition": f"A GDPR Data Processing Addendum is executed by {name}",
            },
            "route": {
                "type": "choice",
                "instructions": "Select vendor onboarding disposition",
                "criteria": {
                    "approve_vendor": "Current attestation and executed DPA with no sanctions match",
                    "manual_security_review": "Missing or expired certification requiring manual review",
                    "reject_vendor": "Confirmed sanctions screening match",
                },
            },
            "maturity": {
                "type": "score",
                "instructions": "Score vendor compliance maturity from 0 to 4",
                "min": 0.0,
                "max": 4.0,
                "direction": "ascending",
                "levels": [
                    "0: sanctions match or prohibition",
                    "1: unverified controls",
                    "2: partial documentation",
                    "3: current attestation and executed DPA",
                    "4: attestation, DPA and continuous monitoring",
                ],
            },
            "renewal_terms": {
                "type": "noul",
                "proposition": f"{name} has agreed to a five year exclusive supply commitment",
            },
        },
    }
    assert_polarity = "supporting" if soc2 else "contradicting"
    dpa_polarity = "supporting" if dpa else "contradicting"
    gold = {
        "certification_active": gold_question(
            True if soc2 else False,
            {
                "ev_attestation": assert_polarity,
                "ev_dpa": "contextual",
                "ev_screening": "contextual",
                "ev_history": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_attestation"],
        ),
        "dpa_executed": gold_question(
            True if dpa else False,
            {
                "ev_attestation": "contextual",
                "ev_dpa": dpa_polarity,
                "ev_screening": "contextual",
                "ev_history": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_dpa"],
        ),
        "route": gold_question(
            decision,
            {
                "ev_attestation": "supporting" if decision == "approve_vendor" else "contextual",
                "ev_dpa": "supporting" if decision == "approve_vendor" else "contextual",
                "ev_screening": "supporting" if decision == "reject_vendor" else "contextual",
                "ev_history": "contextual",
                "ev_policy": "supporting",
            },
            ["ev_policy"],
        ),
        "maturity": gold_question(
            level,
            {
                "ev_attestation": "supporting" if soc2 else "contradicting",
                "ev_dpa": "supporting" if dpa else "contradicting",
                "ev_screening": "contradicting" if not sanctions_clear else "contextual",
                "ev_history": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_attestation"],
        ),
        "renewal_terms": gold_question(
            "UNKNOWN",
            {e["id"]: "contextual" for e in ev},
            [],
            gold_state="UNKNOWN",
        ),
    }
    return payload, gold


def refund_family(idx: int) -> tuple[dict, dict]:
    name = f"Holder {idx:03d}"
    subject = f"case_{idx}"
    duplicate = idx % 2 == 0
    cancelled = idx % 5 == 0
    amount = 120 + idx * 37

    ev = [
        evidence(
            "ev_ledger", "database", f"https://ledger.example/{subject}",
            (
                f"Two settled authorizations for USD {amount} appear under merchant reference M-{idx}."
                if duplicate
                else f"A single settled authorization for USD {amount} appears under merchant reference M-{idx}."
            ),
            subject,
        ),
        evidence(
            "ev_transcript", "ticket", f"https://support.example/{subject}",
            (
                f"{name} explicitly requested cancellation of the pending transfer."
                if cancelled
                else f"{name} asked for the charge to be explained but did not request a cancellation."
            ),
            subject,
        ),
        evidence(
            "ev_policy", "policy_document", "https://policy.example/refunds",
            "Section 2.1 requires a refund when the ledger shows duplicate settlement for the same merchant reference.",
            subject,
        ),
        evidence(
            "ev_profile", "database", f"https://crm.example/{subject}",
            f"{name} has been a customer since 2019 with no prior disputes.", subject,
        ),
    ]
    decision = "duplicate_refund" if duplicate else ("cancel_transfer" if cancelled else "explain_charge")
    level = 2 if duplicate else (1 if cancelled else 0)

    payload = {
        "decisionPrompt": f"Triage billing dispute for {name} from ledger and support transcript.",
        "subject": {"id": subject, "type": "dispute", "name": name},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "financial",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "duplicate_settlement": {
                "type": "noul",
                "proposition": f"Two settled authorizations appear for merchant reference M-{idx}",
            },
            "cancellation_requested": {
                "type": "noul",
                "proposition": f"{name} requested cancellation of the pending transfer",
            },
            "queue": {
                "type": "choice",
                "instructions": "Assign the support queue",
                "criteria": {
                    "duplicate_refund": "The ledger shows duplicate settlement for one merchant reference",
                    "cancel_transfer": "The customer asked to cancel a pending transfer",
                    "explain_charge": "The customer only asked for an explanation",
                },
            },
            "urgency": {
                "type": "score",
                "instructions": "Rate billing urgency from 0 to 3",
                "min": 0.0,
                "max": 3.0,
                "direction": "ascending",
                "levels": [
                    "0: informational question",
                    "1: pending transfer cancellation",
                    "2: confirmed duplicate settlement",
                    "3: duplicate settlement with fraud indicators",
                ],
            },
            "chargeback_filed": {
                "type": "noul",
                "proposition": f"{name} has filed a chargeback with the card network",
            },
        },
    }
    gold = {
        "duplicate_settlement": gold_question(
            True if duplicate else False,
            {
                "ev_ledger": "supporting" if duplicate else "contradicting",
                "ev_transcript": "contextual",
                "ev_policy": "contextual",
                "ev_profile": "contextual",
            },
            ["ev_ledger"],
        ),
        "cancellation_requested": gold_question(
            True if cancelled else False,
            {
                "ev_ledger": "contextual",
                "ev_transcript": "supporting" if cancelled else "contradicting",
                "ev_policy": "contextual",
                "ev_profile": "contextual",
            },
            ["ev_transcript"],
        ),
        "queue": gold_question(
            decision,
            {
                "ev_ledger": "supporting" if duplicate else "contextual",
                "ev_transcript": "supporting" if (cancelled and not duplicate) else "contextual",
                "ev_policy": "supporting",
                "ev_profile": "contextual",
            },
            ["ev_policy"],
        ),
        "urgency": gold_question(
            level,
            {
                "ev_ledger": "supporting" if duplicate else "contextual",
                "ev_transcript": "supporting" if cancelled else "contextual",
                "ev_policy": "contextual",
                "ev_profile": "contextual",
            },
            ["ev_ledger"],
        ),
        "chargeback_filed": gold_question(
            "UNKNOWN",
            {e["id"]: "contextual" for e in ev},
            [],
            gold_state="UNKNOWN",
        ),
    }
    return payload, gold


def pix_family(idx: int) -> tuple[dict, dict]:
    name = f"Cliente {idx:03d}"
    subject = f"pix_{idx}"
    device_mismatch = idx % 3 == 0
    known_beneficiary = idx % 4 != 0
    amount = 250 + idx * 53

    ev = [
        evidence(
            "ev_claim", "ticket", f"https://atendimento.example/{subject}",
            f"{name} afirma que a transferência Pix de R$ {amount},00 foi bloqueada e não saiu da conta.",
            subject, trust="unverified",
        ),
        evidence(
            "ev_device", "api", f"https://radar.example/{subject}/device",
            (
                f"O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de {name}."
                if device_mismatch
                else f"O acesso foi realizado do dispositivo habitual de {name}, já registrado anteriormente."
            ),
            subject,
        ),
        evidence(
            "ev_beneficiary", "database", f"https://pix.example/{subject}/destinatario",
            (
                f"O destinatário da transferência é um beneficiário recorrente de {name}."
                if known_beneficiary
                else f"O destinatário da transferência nunca havia recebido valores de {name}."
            ),
            subject,
        ),
        evidence(
            "ev_policy", "policy_document", "https://politica.example/pix-fraude",
            "A seção 1.3 exige triagem de fraude quando o acesso ocorre de dispositivo incompatível com o histórico do cliente.",
            subject,
        ),
    ]
    decision = "triagem_fraude" if device_mismatch else ("liberacao_padrao" if known_beneficiary else "revisao_manual")
    level = 3 if device_mismatch else (0 if known_beneficiary else 1)

    payload = {
        "decisionPrompt": f"Avaliar alegação de fraude Pix de {name} a partir dos registros disponíveis.",
        "subject": {"id": subject, "type": "cliente", "name": name},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "financial",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "dispositivo_incompativel": {
                "type": "noul",
                "proposition": f"O acesso de {name} ocorreu de um dispositivo incompatível com o histórico",
            },
            "beneficiario_recorrente": {
                "type": "noul",
                "proposition": f"O destinatário é um beneficiário recorrente de {name}",
            },
            "fila": {
                "type": "choice",
                "instructions": "Selecionar a fila de atendimento",
                "criteria": {
                    "triagem_fraude": "Acesso de dispositivo incompatível com o histórico do cliente",
                    "revisao_manual": "Destinatário novo sem indicativo de fraude",
                    "liberacao_padrao": "Dispositivo habitual e beneficiário recorrente",
                },
            },
            "risco": {
                "type": "score",
                "instructions": "Pontuar o risco de fraude de 0 a 4",
                "min": 0.0,
                "max": 4.0,
                "direction": "ascending",
                "levels": [
                    "0: dispositivo habitual e beneficiário recorrente",
                    "1: destinatário novo sem outros indícios",
                    "2: inconsistência parcial não conclusiva",
                    "3: dispositivo incompatível com o histórico",
                    "4: dispositivo incompatível e múltiplas tentativas",
                ],
            },
            "contestacao_registrada": {
                "type": "noul",
                "proposition": f"{name} registrou contestação formal no banco",
            },
        },
    }
    gold = {
        "dispositivo_incompativel": gold_question(
            True if device_mismatch else False,
            {
                "ev_claim": "contextual",
                "ev_device": "supporting" if device_mismatch else "contradicting",
                "ev_beneficiary": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_device"],
        ),
        "beneficiario_recorrente": gold_question(
            True if known_beneficiary else False,
            {
                "ev_claim": "contextual",
                "ev_device": "contextual",
                "ev_beneficiary": "supporting" if known_beneficiary else "contradicting",
                "ev_policy": "contextual",
            },
            ["ev_beneficiary"],
        ),
        "fila": gold_question(
            decision,
            {
                "ev_claim": "contextual",
                "ev_device": "supporting" if device_mismatch else "contextual",
                "ev_beneficiary": "contextual",
                "ev_policy": "supporting",
            },
            ["ev_policy"],
        ),
        "risco": gold_question(
            level,
            {
                "ev_claim": "contextual",
                "ev_device": "supporting" if device_mismatch else "contradicting",
                "ev_beneficiary": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_device"],
        ),
        "contestacao_registrada": gold_question(
            "UNKNOWN",
            {e["id"]: "contextual" for e in ev},
            [],
            gold_state="UNKNOWN",
        ),
    }
    return payload, gold


def contract_family(idx: int) -> tuple[dict, dict]:
    name = f"Counterparty {idx}"
    subject = f"contract_{idx}"
    consistent = idx % 2 == 0
    notice_days = 30 + idx * 5
    auto_renew = idx % 3 != 2

    ev = [
        evidence(
            "ev_msa", "contract", f"https://legal.example/{subject}/msa",
            (
                f"The Master Services Agreement provides automatic renewal for twelve months with {notice_days} days notice."
                if (consistent and auto_renew)
                else f"The Master Services Agreement states that renewal requires written agreement of both parties with {notice_days} days notice."
            ),
            subject,
        ),
        evidence(
            "ev_addendum", "contract", f"https://legal.example/{subject}/addendum",
            (
                f"The regional addendum confirms automatic renewal for twelve months with {notice_days} days notice."
                if consistent
                else "The regional addendum terminates automatic renewal and requires a new signed order form."
            ),
            subject,
        ),
        evidence(
            "ev_email", "email", f"https://mail.example/{subject}/thread",
            f"{name} asked whether the renewal window can be shortened.", subject,
        ),
        evidence(
            "ev_policy", "policy_document", "https://policy.example/legal-review",
            "Section 7 requires legal reconciliation whenever renewal clauses conflict across exhibits.",
            subject,
        ),
    ]
    decision = "standard_renewal" if consistent else "legal_reconciliation"
    level = 0 if consistent else 2

    payload = {
        "decisionPrompt": f"Detect renewal-clause conflicts for {name} across contract exhibits.",
        "subject": {"id": subject, "type": "contract", "name": name},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "sensitive",
        "reference_time": REFERENCE_TIME,
        "evidence": ev,
        "questions": {
            "auto_renewal_consistent": {
                "type": "noul",
                "proposition": "Automatic twelve month renewal is consistent across the master agreement and the addendum",
            },
            "addendum_terminates_renewal": {
                "type": "noul",
                "proposition": "The regional addendum terminates automatic renewal",
            },
            "workflow": {
                "type": "choice",
                "instructions": "Assign the legal workflow step",
                "criteria": {
                    "standard_renewal": "Consistent automatic renewal across every exhibit",
                    "legal_reconciliation": "Conflicting renewal clauses across exhibits",
                },
            },
            "risk": {
                "type": "score",
                "instructions": "Score clause-conflict risk from 0 to 3",
                "min": 0.0,
                "max": 3.0,
                "direction": "ascending",
                "levels": [
                    "0: fully consistent renewal terms",
                    "1: minor drafting difference without conflict",
                    "2: conflicting renewal clauses requiring reconciliation",
                    "3: conflicting clauses plus an expired renewal window",
                ],
            },
            "penalty_clause_present": {
                "type": "noul",
                "proposition": "The agreement contains a liquidated damages penalty clause",
            },
        },
    }
    gold = {
        "auto_renewal_consistent": gold_question(
            True if consistent else False,
            {
                "ev_msa": "supporting" if (consistent and auto_renew) else "contradicting",
                "ev_addendum": "supporting" if consistent else "contradicting",
                "ev_email": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_msa", "ev_addendum"],
        ),
        "addendum_terminates_renewal": gold_question(
            False if consistent else True,
            {
                "ev_msa": "contextual",
                "ev_addendum": "contradicting" if consistent else "supporting",
                "ev_email": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_addendum"],
        ),
        "workflow": gold_question(
            decision,
            {
                "ev_msa": "contextual",
                "ev_addendum": "contextual",
                "ev_email": "contextual",
                "ev_policy": "supporting",
            },
            ["ev_policy"],
        ),
        "risk": gold_question(
            level,
            {
                "ev_msa": "contextual",
                "ev_addendum": "supporting" if not consistent else "contextual",
                "ev_email": "contextual",
                "ev_policy": "contextual",
            },
            ["ev_addendum"],
        ),
        "penalty_clause_present": gold_question(
            "UNKNOWN",
            {e["id"]: "contextual" for e in ev},
            [],
            gold_state="UNKNOWN",
        ),
    }
    return payload, gold


FAMILIES = (
    ("vendor", vendor_family),
    ("refund", refund_family),
    ("pix", pix_family),
    ("contract", contract_family),
)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--per-family", type=int, default=12, help="instances generated per domain family")
    args = ap.parse_args()

    req_dir = OUT / "requests"
    gold_dir = OUT / "gold"
    req_dir.mkdir(parents=True, exist_ok=True)
    gold_dir.mkdir(parents=True, exist_ok=True)
    for stale in list(req_dir.glob("*.json")) + list(gold_dir.glob("*.json")):
        stale.unlink()

    scenarios = []
    questions = 0
    evidence_records = 0
    for family, builder in FAMILIES:
        for idx in range(args.per_family):
            payload, gold = builder(idx)
            sid = f"v99_{family}_{idx:03d}"
            req_path = req_dir / f"{sid}.json"
            gold_path = gold_dir / f"{sid}.json"
            req_path.write_text(json.dumps(payload, indent=2, ensure_ascii=False) + "\n",
                                encoding="utf-8", newline="\n")
            gold_path.write_text(json.dumps(gold, indent=2, ensure_ascii=False) + "\n",
                                encoding="utf-8", newline="\n")
            scenarios.append(
                {
                    "scenario_id": sid,
                    "family": family,
                    "request": req_path.relative_to(ROOT).as_posix(),
                    "gold": gold_path.relative_to(ROOT).as_posix(),
                    "questions": len(payload["questions"]),
                    "evidence": len(payload["evidence"]),
                    "request_sha256": sha256_file(req_path),
                }
            )
            questions += len(payload["questions"])
            evidence_records += len(payload["evidence"])

    manifest = {
        "schema": 1,
        "iteration": "v9.9",
        "corpus_id": "v9_9_generated_decisions_v1",
        "generator": "scripts/build_v9_9_decisions_corpus.py",
        "provenance": {
            "kind": "template_generated",
            "human_annotated": False,
            "public_benchmark": False,
            "sealed_source": False,
            "how_ground_truth_is_derived": (
                "Each evidence excerpt is generated from a structured fact bundle, so its relation to the "
                "question's intended answer is constructed rather than inferred: a record asserting P is "
                "`supporting` for question P, `contradicting` for question not-P, and `contextual` otherwise."
            ),
            "what_this_does_not_measure": (
                "Human annotation agreement or real-world citation quality. It measures whether the runtime's "
                "emitted polarity matches intended semantics on controlled facts."
            ),
        },
        "counts": {
            "scenarios": len(scenarios),
            "questions": questions,
            "evidence_records": evidence_records,
            "families": [f for f, _ in FAMILIES],
            "per_family": args.per_family,
        },
        "scenarios": scenarios,
    }
    AUDIT.mkdir(parents=True, exist_ok=True)
    (AUDIT / "v9.9-decisions-corpus.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    print(json.dumps(manifest["counts"], indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
