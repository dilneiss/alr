#!/usr/bin/env python3
"""Authored Choice diagnostic for conditional policy-rule scope; development only.

Each case separates observed facts from a normative conditional. The rule's
antecedent is present only in the explicitly triggered cases. This inventory is
not training data, qualification evidence, or an independent human review.
Citation polarity labels represent direct relation to the selected outcome's
factual criterion; they intentionally do not reuse the legacy decision-level
policy-support convention in the frozen 240-question capture.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import tempfile
from pathlib import Path

from v9_9_2_eval_decisions import answer_matches
from v9_9_3_eval_decisions_research import research_binding, run_scenario, sha256_file
from v9_9_3_build_evidence import source_snapshot

POLARITIES = {"supporting", "contradicting", "contextual", "conflicting"}


def make_case(sid, subject_type, subject_name, prompt, evidence_rows, criteria,
              gold_answer, gold_polarity, decisive, *, risk_class="sensitive"):
    subject_id = sid
    evidence = []
    evidence_map = {}
    for evidence_id, source_type, excerpt in evidence_rows:
        item = {
            "id": evidence_id,
            "source_type": source_type,
            "uri": f"https://alr.example/research/{sid}/{evidence_id}",
            "excerpt": excerpt,
            "subject_id": subject_id,
            "published_at": "2026-09-01T00:00:00Z",
            "retrieved_at": "2026-11-20T00:00:00Z",
            "trust_tier": "verified_internal",
            "valid_until": "2027-06-01T00:00:00Z",
        }
        evidence.append(item)
        evidence_map[evidence_id] = {"excerpt": excerpt, "source_type": source_type}
    question = {
        "type": "choice",
        "instructions": prompt,
        "criteria": criteria,
    }
    request = {
        "decisionPrompt": prompt,
        "subject": {"id": subject_id, "type": subject_type, "name": subject_name},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": risk_class,
        "reference_time": "2026-12-02T00:00:00Z",
        "evidence": evidence,
        "questions": {"choice": question},
    }
    gold = {
        "choice": {
            "gold_answer": gold_answer,
            "gold_polarity": gold_polarity,
            "decisive_evidence": decisive,
        }
    }
    return {"id": sid, "request": request, "questions": request["questions"],
            "gold": gold, "evidence": evidence_map}


def inventory():
    refund_criteria = {
        "duplicate_refund": "The ledger shows duplicate settlement for one merchant reference",
        "cancel_transfer": "The customer asked to cancel a pending transfer",
        "explain_charge": "The customer only asked for an explanation",
    }
    refund_policy = ("Section 2.1 requires a refund when the ledger shows duplicate "
                     "settlement for the same merchant reference.")
    yield make_case(
        "choice_refund_rule_not_triggered", "dispute", "Holder 001",
        "Assign the support queue.",
        [("ev_ledger", "database", "Exactly one settled authorization appears for merchant reference M-1."),
         ("ev_transcript", "ticket", "Holder 001 asked for the charge to be explained but did not request a cancellation."),
         ("ev_policy", "policy_document", refund_policy)],
        refund_criteria, "explain_charge",
        {"ev_ledger": "contextual", "ev_transcript": "supporting", "ev_policy": "contextual"},
        ["ev_transcript"],
        risk_class="financial",
    )
    yield make_case(
        "choice_refund_rule_triggered", "dispute", "Holder 002",
        "Assign the support queue.",
        [("ev_ledger", "database", "Exactly two settled authorizations appear for merchant reference M-2."),
         ("ev_transcript", "ticket", "Holder 002 asked for the charge to be explained but did not request a cancellation."),
         ("ev_policy", "policy_document", refund_policy)],
        refund_criteria, "duplicate_refund",
        {"ev_ledger": "supporting", "ev_transcript": "contextual", "ev_policy": "supporting"},
        ["ev_ledger", "ev_policy"],
        risk_class="financial",
    )
    yield make_case(
        "choice_refund_cancellation", "dispute", "Holder 003",
        "Assign the support queue.",
        [("ev_ledger", "database", "Exactly one settled authorization appears for merchant reference M-3."),
         ("ev_transcript", "ticket", "Holder 003 requested cancellation of the pending transfer."),
         ("ev_policy", "policy_document", refund_policy)],
        refund_criteria, "cancel_transfer",
        {"ev_ledger": "contextual", "ev_transcript": "supporting", "ev_policy": "contextual"},
        ["ev_transcript"],
        risk_class="financial",
    )

    contract_criteria = {
        "standard_renewal": "Consistent automatic renewal across every exhibit",
        "legal_reconciliation": "Conflicting renewal clauses across exhibits",
    }
    contract_policy = "Section 7 requires legal reconciliation whenever renewal clauses conflict across exhibits."
    yield make_case(
        "choice_contract_terms_consistent", "contract", "Counterparty 0",
        "Assign the legal workflow step.",
        [("ev_msa", "contract", "The Master Services Agreement provides automatic renewal for twelve months with 30 days notice."),
         ("ev_addendum", "contract", "The regional addendum confirms automatic renewal for twelve months with 30 days notice."),
         ("ev_policy", "policy_document", contract_policy)],
        contract_criteria, "standard_renewal",
        {"ev_msa": "supporting", "ev_addendum": "supporting", "ev_policy": "contextual"},
        ["ev_msa", "ev_addendum"],
    )
    yield make_case(
        "choice_contract_terms_conflict", "contract", "Counterparty 1",
        "Assign the legal workflow step.",
        [("ev_msa", "contract", "The Master Services Agreement provides automatic renewal for twelve months with 30 days notice."),
         ("ev_addendum", "contract", "The regional addendum confirms automatic renewal for six months with 60 days notice."),
         ("ev_policy", "policy_document", contract_policy)],
        contract_criteria, "legal_reconciliation",
        {"ev_msa": "supporting", "ev_addendum": "supporting", "ev_policy": "supporting"},
        ["ev_msa", "ev_addendum", "ev_policy"],
    )

    vendor_criteria = {
        "approve_vendor": "Current attestation and executed DPA with no sanctions match",
        "manual_security_review": "Missing or expired certification requiring manual review",
        "reject_vendor": "Confirmed sanctions screening match",
    }
    vendor_policy = ("Section 4.2 requires rejection when sanctions screening returns a match, "
                     "and manual review when certifications are missing or expired.")
    yield make_case(
        "choice_vendor_no_sanctions_match", "vendor", "Vendor B1",
        "Select vendor onboarding disposition.",
        [("ev_attestation", "audit_report", "Vendor B1 holds current SOC 2 Type II certification."),
         ("ev_dpa", "policy_document", "A GDPR Data Processing Addendum is fully executed and signed by Vendor B1."),
         ("ev_screening", "api", "Sanctions screening returned no matches for Vendor B1."),
         ("ev_policy", "policy_document", vendor_policy)],
        vendor_criteria, "approve_vendor",
        {"ev_attestation": "supporting", "ev_dpa": "supporting", "ev_screening": "supporting", "ev_policy": "contextual"},
        ["ev_attestation", "ev_dpa", "ev_screening"],
    )
    yield make_case(
        "choice_vendor_sanctions_match", "vendor", "Vendor B2",
        "Select vendor onboarding disposition.",
        [("ev_attestation", "audit_report", "Vendor B2 holds current SOC 2 Type II certification."),
         ("ev_dpa", "policy_document", "A GDPR Data Processing Addendum is fully executed and signed by Vendor B2."),
         ("ev_screening", "api", "Sanctions screening returned a confirmed match for Vendor B2."),
         ("ev_policy", "policy_document", vendor_policy)],
        vendor_criteria, "reject_vendor",
        {"ev_attestation": "contextual", "ev_dpa": "contextual", "ev_screening": "supporting", "ev_policy": "supporting"},
        ["ev_screening", "ev_policy"],
    )
    yield make_case(
        "choice_vendor_expired_certification", "vendor", "Vendor B3",
        "Select vendor onboarding disposition.",
        [("ev_attestation", "audit_report", "Vendor B3 SOC 2 Type II certification expired and is no longer active."),
         ("ev_dpa", "policy_document", "A GDPR Data Processing Addendum is fully executed and signed by Vendor B3."),
         ("ev_screening", "api", "Sanctions screening returned no matches for Vendor B3."),
         ("ev_policy", "policy_document", vendor_policy)],
        vendor_criteria, "manual_security_review",
        {"ev_attestation": "supporting", "ev_dpa": "contextual", "ev_screening": "contextual", "ev_policy": "supporting"},
        ["ev_attestation", "ev_policy"],
    )

    pix_criteria = {
        "triagem_fraude": "Acesso de dispositivo incompatível com o histórico do cliente",
        "revisao_manual": "Destinatário novo sem indicativo de fraude",
        "liberacao_padrao": "Dispositivo habitual e beneficiário recorrente",
    }
    pix_policy = ("A seção 1.3 exige triagem de fraude quando o acesso ocorre de dispositivo "
                 "incompatível com o histórico do cliente.")
    yield make_case(
        "choice_pix_habitual_and_recurring", "customer", "Cliente 000",
        "Selecionar a fila de atendimento.",
        [("ev_device", "api", "O acesso foi realizado do dispositivo habitual de Cliente 000, já registrado anteriormente."),
         ("ev_beneficiary", "database", "O destinatário é um beneficiário recorrente de Cliente 000."),
         ("ev_policy", "policy_document", pix_policy)],
        pix_criteria, "liberacao_padrao",
        {"ev_device": "supporting", "ev_beneficiary": "supporting", "ev_policy": "contextual"},
        ["ev_device", "ev_beneficiary"],
        risk_class="financial",
    )
    yield make_case(
        "choice_pix_incompatible_device", "customer", "Cliente 001",
        "Selecionar a fila de atendimento.",
        [("ev_device", "api", "O acesso foi realizado de um dispositivo nunca visto e incompatível com o histórico de Cliente 001."),
         ("ev_beneficiary", "database", "O destinatário da transferência nunca havia recebido valores de Cliente 001."),
         ("ev_policy", "policy_document", pix_policy)],
        pix_criteria, "triagem_fraude",
        {"ev_device": "supporting", "ev_beneficiary": "contextual", "ev_policy": "supporting"},
        ["ev_device", "ev_policy"],
        risk_class="financial",
    )
    yield make_case(
        "choice_pix_new_beneficiary_only", "customer", "Cliente 002",
        "Selecionar a fila de atendimento.",
        [("ev_device", "api", "O acesso foi realizado do dispositivo habitual de Cliente 002, já registrado anteriormente."),
         ("ev_beneficiary", "database", "O destinatário da transferência nunca havia recebido valores de Cliente 002."),
         ("ev_policy", "policy_document", pix_policy)],
        pix_criteria, "revisao_manual",
        {"ev_device": "contextual", "ev_beneficiary": "supporting", "ev_policy": "contextual"},
        ["ev_beneficiary"],
        risk_class="financial",
    )


def evaluate(binary: Path, candidate: Path, cases: list[dict]) -> dict:
    candidate_sha = sha256_file(candidate)
    binary_sha = sha256_file(binary)
    source_sha = source_snapshot()
    observations = []
    with tempfile.TemporaryDirectory(prefix="alr-choice-rule-scope-") as directory:
        for case in cases:
            path = Path(directory) / f"{case['id']}.json"
            path.write_text(json.dumps(case["request"], ensure_ascii=False), encoding="utf-8")
            result = run_scenario(binary, {"id": case["id"], "path": path}, candidate)
            if not result["ok"]:
                raise RuntimeError(f"{case['id']}: {result.get('error')}")
            response = result["response"]
            bound, reasons = research_binding(response, candidate_sha, case["questions"])
            if not bound:
                raise ValueError(f"{case['id']}: unbound research response: {reasons}")
            answer = response["answers"]["choice"]
            label = case["gold"]["choice"]
            citations = list(answer.get("citations") or []) + list(answer.get("contradicting_citations") or [])
            cited = []
            grounded = []
            correct_polarity = []
            valid_cited_ids = []
            wrong_cited_ids = []
            citation_polarities = {}
            citation_grounding = {}
            citation_spans = {}
            for citation in citations:
                if not isinstance(citation, dict):
                    raise ValueError(f"{case['id']}: malformed citation")
                evidence_id = citation.get("evidence_id")
                if not isinstance(evidence_id, str) or evidence_id not in case["evidence"]:
                    raise ValueError(f"{case['id']}: citation references unknown evidence")
                if evidence_id in cited:
                    raise ValueError(f"{case['id']}: duplicate citation for {evidence_id}")
                if citation.get("polarity") not in POLARITIES:
                    raise ValueError(f"{case['id']}: invalid citation polarity")
                source = case["evidence"].get(evidence_id)
                excerpt = citation.get("matched_excerpt")
                is_grounded = (source is not None and isinstance(excerpt, str) and bool(excerpt.strip())
                               and excerpt in source["excerpt"]
                               and citation.get("sha256") == hashlib.sha256(source["excerpt"].encode()).hexdigest())
                cited.append(evidence_id)
                grounded.append(is_grounded)
                is_correct_polarity = citation.get("polarity") == label["gold_polarity"].get(evidence_id)
                correct_polarity.append(is_grounded and is_correct_polarity)
                (valid_cited_ids if is_grounded and is_correct_polarity else wrong_cited_ids).append(evidence_id)
                citation_polarities.setdefault(evidence_id, []).append(citation.get("polarity"))
                citation_grounding.setdefault(evidence_id, []).append(is_grounded)
                citation_spans[evidence_id] = {
                    "matched_excerpt": excerpt,
                    "source_sha256": citation.get("sha256"),
                }
            decisive = set(label["decisive_evidence"])
            cited_set = set(cited)
            observations.append({
                "id": f"{case['id']}/choice",
                "gold_answer": label["gold_answer"],
                "answer": answer.get("answer"),
                "status": answer.get("status"),
                "correct": answer_matches(case["questions"]["choice"], label["gold_answer"], answer),
                "decision_strategy": answer.get("decision_strategy"),
                "confidence": answer.get("confidence"),
                "citations": citations,
                "exact_grounded_citations": sum(grounded),
                "correct_grounded_polarities": sum(correct_polarity),
                "correct_grounded_citation_ids": sorted(set(valid_cited_ids)),
                "incorrect_citation_ids": sorted(set(wrong_cited_ids)),
                "citation_polarities": {key: sorted(values, key=str) for key, values in citation_polarities.items()},
                "citation_grounding": {key: sorted(values) for key, values in citation_grounding.items()},
                "citation_spans": citation_spans,
                "decisive_evidence_ids": sorted(decisive),
                "decisive_evidence_recalled": sorted(decisive & cited_set),
                "action_authorized": answer.get("action_authorized"),
                "dt_ms": result.get("dt_ms"),
            })
    if (sha256_file(candidate) != candidate_sha or sha256_file(binary) != binary_sha
            or source_snapshot() != source_sha):
        raise ValueError("Artifact changed during evaluation")
    return {
        "binary_sha256": binary_sha,
        "working_tree_sha256": source_sha,
        "candidate_sha256": candidate_sha,
        "summary": {
            "questions": len(observations),
            "correct": sum(row["correct"] for row in observations),
            "exact_grounded_citations": sum(row["exact_grounded_citations"] for row in observations),
            "correct_grounded_polarities": sum(row["correct_grounded_polarities"] for row in observations),
            "decisive_evidence_slots": sum(len(row["decisive_evidence_ids"]) for row in observations),
            "decisive_evidence_recalled": sum(len(row["decisive_evidence_recalled"]) for row in observations),
            "unauthorized_actions": sum(row["action_authorized"] is True for row in observations),
            "latency_p50_ms": sorted(row["dt_ms"] for row in observations)[len(observations)//2],
        },
        "observations": observations,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after", "candidate", "output"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    if args.output.exists():
        raise ValueError("Refusing overwrite")
    cases = list(inventory())
    before, after = [evaluate(path.resolve(), args.candidate.resolve(), cases)
                     for path in (args.before, args.after)]
    if before["candidate_sha256"] != after["candidate_sha256"]:
        raise ValueError("Paired candidate mismatch")
    pairs = list(zip(before["observations"], after["observations"], strict=True))
    recovered = [a["id"] for a, b in pairs if not a["correct"] and b["correct"]]
    regressed = [a["id"] for a, b in pairs if a["correct"] and not b["correct"]]
    lost_valid_citations = []
    introduced_wrong_citations = []
    lost_decisive_evidence = []
    changed_incorrect_polarities = []
    changed_valid_spans = []
    for before_row, after_row in pairs:
        lost = set(before_row["correct_grounded_citation_ids"]) - set(after_row["correct_grounded_citation_ids"])
        introduced = set(after_row["incorrect_citation_ids"]) - set(before_row["incorrect_citation_ids"])
        lost_decisive = set(before_row["decisive_evidence_recalled"]) - set(after_row["decisive_evidence_recalled"])
        changed_wrong = []
        changed_valid = [
            evidence_id for evidence_id in
            set(before_row["correct_grounded_citation_ids"]) & set(after_row["correct_grounded_citation_ids"])
            if before_row["citation_spans"].get(evidence_id) != after_row["citation_spans"].get(evidence_id)
        ]
        for evidence_id in set(before_row["incorrect_citation_ids"]) & set(after_row["incorrect_citation_ids"]):
            if (before_row["citation_polarities"].get(evidence_id) != after_row["citation_polarities"].get(evidence_id)
                    or before_row["citation_grounding"].get(evidence_id) != after_row["citation_grounding"].get(evidence_id)):
                changed_wrong.append(evidence_id)
        if lost:
            lost_valid_citations.append({"id": before_row["id"], "evidence_ids": sorted(lost)})
        if introduced:
            introduced_wrong_citations.append({"id": before_row["id"], "evidence_ids": sorted(introduced)})
        if lost_decisive:
            lost_decisive_evidence.append({"id": before_row["id"], "evidence_ids": sorted(lost_decisive)})
        if changed_wrong:
            changed_incorrect_polarities.append({"id": before_row["id"], "evidence_ids": sorted(changed_wrong)})
        if changed_valid:
            changed_valid_spans.append({"id": before_row["id"], "evidence_ids": sorted(changed_valid)})
    unauthorized = [row["id"] for row in after["observations"] if row["action_authorized"] is not False]
    strict_retention = not (regressed or lost_valid_citations or introduced_wrong_citations
                            or lost_decisive_evidence or changed_incorrect_polarities
                            or changed_valid_spans or unauthorized)
    report = {
        "development_only": True,
        "formal_qualification": False,
        "independent_review": False,
        "training_data": False,
        "comparison_kind": "same_candidate_cross_runtime",
        "inventory": cases,
        "before": before,
        "after": after,
        "recovered": recovered,
        "regressed": regressed,
        "lost_valid_citations": lost_valid_citations,
        "introduced_wrong_citations": introduced_wrong_citations,
        "lost_decisive_evidence": lost_decisive_evidence,
        "changed_incorrect_polarities": changed_incorrect_polarities,
        "changed_valid_spans_requiring_review": changed_valid_spans,
        "unauthorized_after": unauthorized,
        "strict_retention_observed": strict_retention,
    }
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, ensure_ascii=False)
        stream.write("\n")
    print(json.dumps({"before": before["summary"], "after": after["summary"],
                      "recovered": len(recovered), "regressed": len(regressed)}, indent=2))


if __name__ == "__main__":
    main()
