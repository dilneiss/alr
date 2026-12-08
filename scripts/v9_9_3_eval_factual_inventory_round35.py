#!/usr/bin/env python3
"""Authored round-35 holdout: explicit possession/absence Choice inventories.

Development only, distinct from the round-34 policy inventory and from the
240-question vendor/refund/pix/contract benchmark. No normative rules, model
training, threshold selection, protected partition access or formal qualification.
The gold labels reflect explicit observations for an identified subject. Missing
facts are not negative facts. A choice requires exactly one established
alternative and evidence excluding its rivals; overlapping true alternatives
are ambiguous. A conflicting observation cannot be silently resolved.

Citation gold is relative to the selected criterion, with explicit supporting
conjuncts counted individually. Evidence that excludes a rival without directly
supporting the selected criterion is contextual but can be decisive. For a null
gold choice, there is no selected criterion; citations are contextual and
conflict/ambiguity witnesses are separately included in decisive recall.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

# Reuse the measurement implementation only. This module never calls the
# round-34 inventory, nor loads its requests, labels or measured predictions.
from v9_9_3_eval_policy_applicability_round34 import compare, digest, evaluate
from v9_9_3_eval_decisions_research import sha256_file


def inventory() -> list[dict]:
    cases = []

    def add(domain, variant, subject, criteria, facts, gold, *, supporting=(),
            decisive=(), conflict=False, excluded=()):
        sid = f"{domain}_{variant}"
        subject_id = subject.lower().replace(" ", "-")
        evidence = [
            {
                "id": evidence_id,
                "source_type": "audit_report",
                "uri": f"https://alr.example/round35/{sid}/{evidence_id}",
                "excerpt": excerpt,
                # A foreign textual ID may still appear inside a document
                # assigned to the target; textual and metadata scope are
                # independent controls.
                "subject_id": "unrelated-entity" if evidence_id in excluded else subject_id,
                "trust_tier": "unverified",
                "published_at": "2026-11-01T00:00:00Z",
                "retrieved_at": "2026-11-02T00:00:00Z",
                "valid_until": "2027-01-01T00:00:00Z",
            }
            for evidence_id, excerpt in facts
        ]
        ids = {r["id"] for r in evidence}
        assert len(ids) == len(evidence)
        assert set(supporting) <= set(decisive) <= ids - set(excluded)
        assert set(excluded) <= ids
        assert gold is None or gold in criteria
        assert not conflict or gold is None
        prompt = (
            f"Which factual alternative is established for {subject}? "
            "Select only a uniquely established alternative. "
            "Do not assume missing facts or resolve conflicting observations."
        )
        request = {
            "decisionPrompt": prompt,
            "subject": {"id": subject_id, "type": domain, "name": subject},
            "compatibility": "exa_decisions",
            "profile": "balanced",
            "risk_class": "sensitive",
            "reference_time": "2026-12-02T00:00:00Z",
            "evidence": evidence,
            "questions": {"choice": {"type": "choice", "instructions": prompt, "criteria": criteria}},
        }
        cases.append({
            "id": sid, "domain": domain, "variant": variant, "request": request,
            "gold_answer": gold, "gold_conflict": conflict,
            "gold_polarity": {r["id"]: "supporting" if r["id"] in supporting else "contextual"
                              for r in evidence if r["id"] not in excluded},
            "decisive": sorted(decisive), "excluded": sorted(excluded),
        })

    # Complementary atomic possession alternatives.
    s = "Submersible 318"
    c = {"left": "Submersible 318 has a sampling arm",
         "right": "Submersible 318 has no sampling arm"}
    add("marine", "positive", s, c,
        [("a", "Submersible 318 has a sampling arm.")], "left",
        supporting=["a"], decisive=["a"])
    add("marine", "negative_paraphrase", s, c,
        [("a", "Submersible 318 does not have a sampling arm.")], "right",
        supporting=["a"], decisive=["a"])
    add("marine", "missing", s, c,
        [("a", "Submersible 318 has a navigation lamp.")], None)
    add("marine", "hypothetical", s, c,
        [("a", "If Submersible 318 has a sampling arm, the crew could collect specimens.")], None)
    add("marine", "foreign_text", s, c,
        [("a", "Submersible 319 has a sampling arm."),
         ("b", "Submersible 318 has no sampling arm.")], "right",
        supporting=["b"], decisive=["b"])
    add("marine", "conflict", s, c,
        [("a", "Submersible 318 has a sampling arm."),
         ("b", "Submersible 318 has no sampling arm.")], None,
        decisive=["a", "b"], conflict=True)

    # Conjunctive alternatives: explicit all-positive and all-negative states.
    # Mixed states do not establish either alternative.
    s = "Core 427"
    c = {"left": "Core 427 has a quartz vein and a clay seam",
         "right": "Core 427 has no quartz vein and has no clay seam"}
    add("geology", "both_positive_split", s, c,
        [("a", "Core 427 has a quartz vein."),
         ("b", "Core 427 has a clay seam.")], "left",
        supporting=["a", "b"], decisive=["a", "b"])
    add("geology", "both_absent_split", s, c,
        [("a", "Core 427 has no quartz vein."),
         ("b", "Core 427 does not have a clay seam.")], "right",
        supporting=["a", "b"], decisive=["a", "b"])
    add("geology", "mixed", s, c,
        [("a", "Core 427 has a quartz vein."),
         ("b", "Core 427 has no clay seam.")], None)
    add("geology", "missing_conjunct", s, c,
        [("a", "Core 427 has a quartz vein.")], None)
    add("geology", "foreign_conjunct", s, c,
        [("a", "Core 427 has a quartz vein."),
         ("b", "Core 428 has a clay seam.")], None)
    add("geology", "both_positive_single", s, c,
        [("a", "Core 427 has a quartz vein and a clay seam.")], "left",
        supporting=["a"], decisive=["a"])

    # Inclusive OR is satisfied by either or both disjuncts; its complement
    # requires two explicit absences, not one absence plus silence.
    s = "Console 596"
    c = {"left": "Console 596 has a dimmer module or a relay module",
         "right": "Console 596 does not have a dimmer module and does not have a relay module"}
    add("theater", "one_positive", s, c,
        [("a", "Console 596 has a relay module.")], "left",
        supporting=["a"], decisive=["a"])
    add("theater", "both_absent", s, c,
        [("a", "Console 596 has no dimmer module."),
         ("b", "Console 596 does not have a relay module.")], "right",
        supporting=["a", "b"], decisive=["a", "b"])
    add("theater", "one_absence", s, c,
        [("a", "Console 596 does not have a relay module.")], None)
    add("theater", "both_positive", s, c,
        [("a", "Console 596 has a dimmer module."),
         ("b", "Console 596 has a relay module.")], "left",
        supporting=["a", "b"], decisive=["a", "b"])
    add("theater", "future_possible", s, c,
        [("a", "Console 596 has no dimmer module."),
         ("b", "Console 596 may have a relay module after the next upgrade.")], None)
    add("theater", "conflicting", s, c,
        [("a", "Console 596 has a dimmer module."),
         ("b", "Console 596 has no dimmer module."),
         ("c", "Console 596 has no relay module.")], None,
        decisive=["a", "b", "c"], conflict=True)

    # A three-way nonexclusive inventory: both observed positive alternatives
    # are a tie even though both are valid facts. Rival absence can establish
    # a unique choice, but an unobserved rival cannot.
    s = "Press 703"
    c = {"alpha": "Press 703 has a feeder attachment",
         "beta": "Press 703 has a numbering attachment",
         "gamma": "Press 703 has no feeder attachment and no numbering attachment"}
    add("printing", "unique_first", s, c,
        [("a", "Press 703 has a feeder attachment."),
         ("b", "Press 703 does not have a numbering attachment.")], "alpha",
        supporting=["a"], decisive=["a", "b"])
    add("printing", "unique_second", s, c,
        [("a", "Press 703 has no feeder attachment."),
         ("b", "Press 703 has a numbering attachment.")], "beta",
        supporting=["b"], decisive=["a", "b"])
    add("printing", "unique_neither", s, c,
        [("a", "Press 703 does not have a feeder attachment."),
         ("b", "Press 703 has no numbering attachment.")], "gamma",
        supporting=["a", "b"], decisive=["a", "b"])
    add("printing", "ambiguous_both_true", s, c,
        [("a", "Press 703 has a feeder attachment."),
         ("b", "Press 703 has a numbering attachment.")], None,
        decisive=["a", "b"])
    add("printing", "unknown_rival", s, c,
        [("a", "Press 703 has a feeder attachment.")], None)
    add("printing", "foreign_metadata", s, c,
        [("a", "Press 703 has a feeder attachment."),
         ("b", "Press 703 has no numbering attachment.")], None, excluded=["b"])

    assert len(cases) == 24 and len({c["id"] for c in cases}) == 24
    return cases


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", required=True, type=Path)
    parser.add_argument("--after", type=Path, help="Omit for baseline-only diagnostic.")
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--output", type=Path, help="Optional new report file; default is stdout.")
    args = parser.parse_args()
    if args.output and args.output.exists():
        parser.error("Refusing to overwrite an existing report.")
    cases = inventory()
    inventory_sha = digest(json.dumps(cases, sort_keys=True, ensure_ascii=False, separators=(",", ":")))
    candidate = args.candidate.resolve()
    before = evaluate(args.before.resolve(), candidate, cases)
    after = evaluate(args.after.resolve(), candidate, cases) if args.after else None
    report = {
        "development_only": True,
        "formal_qualification": False,
        "independent_human_review": False,
        "training_data": False,
        "comparison_kind": "same_candidate_cross_runtime" if after else "baseline_only",
        "inventory_sha256": inventory_sha,
        "script_sha256": sha256_file(Path(__file__)),
        "harness_sha256": sha256_file(Path(__file__).with_name(
            "v9_9_3_eval_policy_applicability_round34.py")),
        "inventory": cases,
        "before": before,
        "after": after,
        "comparison": compare(before, after) if after else None,
    }
    if args.output:
        with args.output.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, ensure_ascii=False, allow_nan=False)
            stream.write("\n")
        print(json.dumps({"before": before["summary"],
                          "after": after["summary"] if after else None,
                          "comparison": report["comparison"]}, indent=2))
    else:
        print(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()
