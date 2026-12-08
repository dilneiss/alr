#!/usr/bin/env python3
"""End-to-end Noul document-agreement diagnostic; development only.

Exercises the real Decisions API with two named documents, including subject,
trust, mismatch, and ambiguous-third-document counterexamples. It is not
training data, qualification evidence, or independent human review.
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


PROPOSITION = "Automatic twelve month renewal is consistent across the master agreement and the addendum"


def make_case(sid, documents, expected, *, polarities=None, decisive=None, proposition=PROPOSITION):
    evidence = []
    evidence_map = {}
    for item in documents:
        evidence.append({
            "id": item["id"],
            "source_type": "contract",
            "uri": item["uri"],
            "excerpt": item["excerpt"],
            "subject_id": item["subject_id"],
            "published_at": "2026-09-01T00:00:00Z",
            "retrieved_at": "2026-11-20T00:00:00Z",
            "trust_tier": item.get("trust_tier", "verified_internal"),
            "valid_until": "2027-06-01T00:00:00Z",
        })
        evidence_map[item["id"]] = item["excerpt"]
    question = {"type": "noul", "proposition": proposition}
    request = {
        "decisionPrompt": "Check whether renewal terms agree across the named contract exhibits.",
        "subject": {"id": "contract_0", "type": "contract", "name": "Counterparty 0"},
        "compatibility": "exa_decisions",
        "profile": "balanced",
        "risk_class": "sensitive",
        "reference_time": "2026-12-02T00:00:00Z",
        "evidence": evidence,
        "questions": {"consistency": question},
    }
    if polarities is None:
        polarity = {"TRUE": "supporting", "FALSE": "contradicting", "UNKNOWN": "contextual"}[expected]
        polarities = {item["id"]: polarity for item in documents}
    if decisive is None:
        decisive = ["ev_msa", "ev_addendum"] if expected in ("TRUE", "FALSE") else []
    return {
        "id": sid,
        "request": request,
        "questions": request["questions"],
        "gold": {"consistency": {"gold_answer": {"TRUE": True, "FALSE": False, "UNKNOWN": "UNKNOWN"}[expected],
                                  "gold_polarity": polarities,
                                  "decisive_evidence": decisive}},
        "evidence": evidence_map,
    }


def inventory():
    msa = {
        "id": "ev_msa", "uri": "https://alr.example/contracts/contract_0/msa",
        "subject_id": "contract_0",
        "excerpt": "The Master Services Agreement provides automatic renewal for twelve months with 30 days notice.",
    }
    addendum = {
        "id": "ev_addendum", "uri": "https://alr.example/contracts/contract_0/addendum",
        "subject_id": "contract_0",
        "excerpt": "The regional addendum confirms automatic renewal for twelve months with 30 days notice.",
    }
    yield make_case("document_agreement_exact", [msa, addendum], "TRUE")

    mismatch_msa = dict(msa, excerpt="The Master Services Agreement provides automatic renewal for twelve months with 30 days notice.")
    mismatch_addendum = dict(addendum, excerpt="The regional addendum specifies automatic renewal is disabled.")
    yield make_case(
        "document_agreement_mismatch", [mismatch_msa, mismatch_addendum], "FALSE",
        polarities={"ev_msa": "supporting", "ev_addendum": "contradicting"},
        proposition="Automatic renewal is consistent across the master agreement and the addendum",
    )

    different_duration = dict(addendum, excerpt="The regional addendum confirms automatic renewal for six months with 60 days notice.")
    yield make_case(
        "document_agreement_duration_mismatch", [msa, different_duration], "FALSE",
        polarities={"ev_msa": "supporting", "ev_addendum": "contradicting"},
    )

    other_subject = dict(addendum, subject_id="contract_1")
    yield make_case("document_agreement_subject_mismatch", [msa, other_subject], "UNKNOWN")

    untrusted = dict(addendum, trust_tier="unverified")
    yield make_case("document_agreement_untrusted_source", [msa, untrusted], "UNKNOWN")

    ambiguous = {
        "id": "ev_combined_summary",
        "uri": "https://alr.example/contracts/contract_0/summary",
        "subject_id": "contract_0",
        "excerpt": "The combined legal summary compares the Master Services Agreement and the regional addendum.",
    }
    yield make_case("document_agreement_ambiguous_third_source", [msa, addendum, ambiguous], "UNKNOWN")


def evaluate(binary: Path, candidate: Path, cases: list[dict]) -> dict:
    candidate_sha = sha256_file(candidate)
    binary_sha = sha256_file(binary)
    source_sha = source_snapshot()
    observations = []
    with tempfile.TemporaryDirectory(prefix="alr-document-consistency-") as directory:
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
            answer = response["answers"]["consistency"]
            label = case["gold"]["consistency"]
            citations = list(answer.get("citations") or []) + list(answer.get("contradicting_citations") or [])
            valid_ids, wrong_ids, decisive_ids = [], [], set(label["decisive_evidence"])
            cited_ids = []
            citation_polarities = {}
            citation_grounding = {}
            citation_spans = {}
            for citation in citations:
                if not isinstance(citation, dict):
                    raise ValueError(f"{case['id']}: malformed citation")
                evidence_id = citation.get("evidence_id")
                if not isinstance(evidence_id, str) or evidence_id not in case["evidence"]:
                    raise ValueError(f"{case['id']}: citation references unknown evidence")
                if evidence_id in cited_ids:
                    raise ValueError(f"{case['id']}: duplicate citation for {evidence_id}")
                if citation.get("polarity") not in POLARITIES:
                    raise ValueError(f"{case['id']}: invalid citation polarity")
                source = case["evidence"][evidence_id]
                excerpt = citation.get("matched_excerpt")
                grounded = (isinstance(excerpt, str) and bool(excerpt.strip())
                            and excerpt in source
                            and citation.get("sha256") == hashlib.sha256(source.encode()).hexdigest())
                polarity_ok = citation.get("polarity") == label["gold_polarity"].get(evidence_id)
                cited_ids.append(evidence_id)
                (valid_ids if grounded and polarity_ok else wrong_ids).append(evidence_id)
                citation_polarities.setdefault(evidence_id, []).append(citation.get("polarity"))
                citation_grounding.setdefault(evidence_id, []).append(grounded)
                citation_spans[evidence_id] = {
                    "matched_excerpt": excerpt,
                    "source_sha256": citation.get("sha256"),
                }
            state = answer.get("state")
            correct = answer_matches(case["questions"]["consistency"], label["gold_answer"], answer)
            observations.append({
                "id": f"{case['id']}/consistency",
                "gold_answer": label["gold_answer"],
                "state": state,
                "status": answer.get("status"),
                "correct": correct,
                "decision_strategy": answer.get("decision_strategy"),
                "confidence": answer.get("confidence"),
                "correct_grounded_citation_ids": sorted(set(valid_ids)),
                "incorrect_citation_ids": sorted(set(wrong_ids)),
                "citation_polarities": {key: sorted(values, key=str) for key, values in citation_polarities.items()},
                "citation_grounding": {key: sorted(values) for key, values in citation_grounding.items()},
                "citation_spans": citation_spans,
                "decisive_evidence_ids": sorted(decisive_ids),
                "decisive_evidence_recalled": sorted(decisive_ids & set(cited_ids)),
                "action_authorized": answer.get("action_authorized"),
                "dt_ms": result.get("dt_ms"),
            })
    if (sha256_file(candidate) != candidate_sha or sha256_file(binary) != binary_sha
            or source_snapshot() != source_sha):
        raise ValueError("Artifact changed during evaluation")
    return {
        "candidate_sha256": candidate_sha,
        "binary_sha256": binary_sha,
        "working_tree_sha256": source_sha,
        "summary": {
            "questions": len(observations),
            "correct": sum(row["correct"] for row in observations),
            "correct_unknown": sum(row["correct"] and row["gold_answer"] == "UNKNOWN" for row in observations),
            "correct_grounded_citations": sum(len(row["correct_grounded_citation_ids"]) for row in observations),
            "decisive_evidence_slots": sum(len(row["decisive_evidence_ids"]) for row in observations),
            "decisive_evidence_recalled": sum(len(row["decisive_evidence_recalled"]) for row in observations),
            "unauthorized_actions": sum(row["action_authorized"] is True for row in observations),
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
        "paired_answer_retention": not regressed,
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
