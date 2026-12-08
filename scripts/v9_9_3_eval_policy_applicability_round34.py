#!/usr/bin/env python3
"""Fresh authored, development-only Choice policy applicability diagnostic.

The regression manifest contains vendor, refund, pix and contract families.
This inventory instead uses observatory, greenhouse, museum conservation,
pottery and trail operations. It is not training or formal qualification
evidence, and has not been independently human reviewed.

Golds are authored before execution. A rule alone never establishes its
antecedent. Citation polarity is relative to the selected factual criterion:
an asserted necessary component of a conjunction is supporting; a normative
rule is contextual even when triggered. With no unique selection, citations
are contextual (no selected criterion exists); conflict witnesses are scored
separately through decisive recall. An excluded foreign record must not be cited.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import statistics
import tempfile
from collections import defaultdict
from pathlib import Path

from v9_9_3_eval_decisions_research import research_binding, run_scenario, sha256_file

POLARITIES = {"supporting", "contradicting", "contextual", "conflicting"}
ROOT = Path(__file__).resolve().parent.parent


def digest(text: str) -> str:
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def inventory() -> list[dict]:
    cases = []

    def add(domain, variant, subject, criteria, rule, facts, gold, supporting=(),
            decisive=(), *, conflict=False, foreign=()):
        sid = f"{domain}_{variant}"
        evidence = []
        for evidence_id, excerpt in [("rule", rule), *facts]:
            item = {
                "id": evidence_id,
                "source_type": "policy_document" if evidence_id == "rule" else "audit_report",
                "uri": f"https://alr.example/round34/{sid}/{evidence_id}",
                "excerpt": excerpt,
                "subject_id": "foreign-record" if evidence_id in foreign else sid,
                "published_at": "2026-11-01T00:00:00Z",
                "retrieved_at": "2026-11-02T00:00:00Z",
                "valid_until": "2027-01-01T00:00:00Z",
                "trust_tier": "unverified",
            }
            evidence.append(item)
        assert set(supporting) <= set(decisive)
        assert set(decisive).isdisjoint(foreign)
        assert gold is None or gold in criteria
        assert not conflict or gold is None
        prompt = (
            f"Select the applicable factual criterion for {subject} from the records. "
            "Require the complete condition to be observed for this subject. "
            "If no unique criterion can be established, abstain."
        )
        request = {
            "decisionPrompt": prompt,
            "subject": {"id": sid, "type": domain, "name": subject},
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
                              for r in evidence if r["id"] not in foreign},
            "decisive": sorted(decisive), "excluded": sorted(foreign),
        })

    c = {"option_a": "Dome 71 has an obstructed shutter",
         "option_b": "Dome 71 has an unobstructed shutter"}
    r = "If Dome 71 has an obstructed shutter, stop the telescope slew."
    s = "Dome 71"
    add("observatory", "triggered", s, c, r,
        [("inspection", "Inspection confirms Dome 71 has an obstructed shutter.")],
        "option_a", ["inspection"], ["inspection"])
    add("observatory", "refuted", s, c, r,
        [("inspection", "Dome 71 has an unobstructed shutter.")],
        "option_b", ["inspection"], ["inspection"])
    add("observatory", "rule_only", s, c, r, [], None)
    add("observatory", "uncertain", s, c, r,
        [("note", "A shutter obstruction at Dome 71 is suspected but has not been checked.")], None)
    add("observatory", "conflicting", s, c, r,
        [("inspection", "Dome 71 has an obstructed shutter."),
         ("second", "Dome 71 has an unobstructed shutter.")],
        None, decisive=["inspection", "second"], conflict=True)
    add("observatory", "cross_entity", s, c, r,
        [("other", "Dome 72 has an obstructed shutter."),
         ("inspection", "Dome 71 has an unobstructed shutter.")],
        "option_b", ["inspection"], ["inspection"])
    add("observatory", "foreign_metadata", s, c, r,
        [("other", "Dome 71 has an obstructed shutter.")], None, foreign=["other"])

    c = {"option_a": "Bed 43 has a dry root zone and a functioning irrigation valve",
         "option_b": "Bed 43 has a saturated root zone"}
    r = ("Water Bed 43 only if its root zone is dry and its irrigation valve is functioning. "
         "If the root zone is saturated, suspend watering.")
    s = "Bed 43"
    add("greenhouse", "all_observed", s, c, r,
        [("soil", "Bed 43 has a dry root zone."),
         ("valve", "Bed 43 has a functioning irrigation valve.")],
        "option_a", ["soil", "valve"], ["soil", "valve"])
    add("greenhouse", "negative", s, c, r,
        [("soil", "Bed 43 has a saturated root zone."),
         ("valve", "Bed 43 has a functioning irrigation valve.")],
        "option_b", ["soil"], ["soil"])
    add("greenhouse", "missing_second", s, c, r,
        [("soil", "Bed 43 has a dry root zone.")], None)
    add("greenhouse", "false_second", s, c, r,
        [("soil", "Bed 43 has a dry root zone."),
         ("valve", "The irrigation valve of Bed 43 is not functioning.")], None)
    add("greenhouse", "cross_entity_second", s, c, r,
        [("soil", "Bed 43 has a dry root zone."),
         ("valve", "Bed 44 has a functioning irrigation valve.")], None)
    add("greenhouse", "conflicting", s, c, r,
        [("soil", "Bed 43 has a dry root zone."),
         ("other_soil", "Bed 43 has a saturated root zone."),
         ("valve", "Bed 43 has a functioning irrigation valve.")],
        None, decisive=["soil", "other_soil", "valve"], conflict=True)

    c = {"option_a": "Panel 52 has active flaking or active mold",
         "option_b": "Panel 52 has neither active flaking nor active mold"}
    r = ("Whenever a panel has active flaking or active mold, move it to conservation. "
         "Panels with neither condition can remain on display.")
    s = "Panel 52"
    add("museum", "first_disjunct", s, c, r,
        [("report", "Panel 52 has active flaking and no active mold.")],
        "option_a", ["report"], ["report"])
    add("museum", "second_disjunct", s, c, r,
        [("report", "Panel 52 has active mold.")],
        "option_a", ["report"], ["report"])
    add("museum", "both_refuted", s, c, r,
        [("surface", "Panel 52 has no active flaking."),
         ("culture", "Panel 52 has no active mold.")],
        "option_b", ["surface", "culture"], ["surface", "culture"])
    add("museum", "one_refuted", s, c, r,
        [("culture", "Panel 52 has no active mold.")], None)
    add("museum", "forecast", s, c, r,
        [("report", "Panel 52 may develop active mold next month.")], None)
    add("museum", "cross_entity", s, c, r,
        [("report", "Panel 53 has active mold."),
         ("surface", "Panel 52 has no active flaking.")], None)

    c = {"option_a": "Kiln 63 has a cracked shelf",
         "option_b": "Kiln 63 has an intact shelf"}
    r = "The firing procedure mandates shelf replacement whenever a kiln shelf is cracked."
    s = "Kiln 63"
    add("pottery", "triggered", s, c, r,
        [("check", "Kiln 63 has a cracked shelf.")],
        "option_a", ["check"], ["check"])
    add("pottery", "negative", s, c, r,
        [("check", "Kiln 63 has an intact shelf.")],
        "option_b", ["check"], ["check"])
    add("pottery", "hypothetical", s, c, r,
        [("note", "Suppose Kiln 63 has a cracked shelf; the next firing would be delayed.")], None)
    add("pottery", "question", s, c, r,
        [("note", "Does Kiln 63 have a cracked shelf?")], None)
    add("pottery", "conflicting", s, c, r,
        [("check", "Kiln 63 has a cracked shelf."),
         ("second", "Kiln 63 has an intact shelf.")],
        None, decisive=["check", "second"], conflict=True)
    add("pottery", "cross_entity", s, c, r,
        [("other", "Kiln 64 has a cracked shelf.")], None)

    c = {"option_a": "Trail 84 has a blocked culvert and standing water",
         "option_b": "Trail 84 has a clear culvert and no standing water"}
    r = ("When the culvert is blocked and standing water is present, schedule drainage work. "
         "A clear culvert with no standing water requires routine inspection.")
    s = "Trail 84"
    add("trail", "all_observed", s, c, r,
        [("culvert", "Trail 84 has a blocked culvert."),
         ("water", "Trail 84 has standing water.")],
        "option_a", ["culvert", "water"], ["culvert", "water"])
    add("trail", "negative_complete", s, c, r,
        [("culvert", "Trail 84 has a clear culvert."),
         ("water", "Trail 84 has no standing water.")],
        "option_b", ["culvert", "water"], ["culvert", "water"])
    add("trail", "mixed_conditions", s, c, r,
        [("culvert", "Trail 84 has a blocked culvert."),
         ("water", "Trail 84 has no standing water.")], None)
    add("trail", "missing_second", s, c, r,
        [("culvert", "Trail 84 has a blocked culvert.")], None)
    add("trail", "cross_entity_second", s, c, r,
        [("culvert", "Trail 84 has a blocked culvert."),
         ("water", "Trail 85 has standing water.")], None)
    add("trail", "irrelevant_policy", s, c,
        "If a picnic shelter has broken glazing, close the shelter.",
        [("culvert", "Trail 84 has a clear culvert."),
         ("water", "Trail 84 has no standing water.")],
        "option_b", ["culvert", "water"], ["culvert", "water"])

    assert len(cases) == 31 and len({c["id"] for c in cases}) == len(cases)
    return cases


def evaluate(binary: Path, candidate: Path, cases: list[dict]) -> dict:
    binary_sha, candidate_sha = sha256_file(binary), sha256_file(candidate)
    rows = []
    with tempfile.TemporaryDirectory(prefix="alr-round34-policy-") as directory:
        for case in cases:
            path = Path(directory) / f"{case['id']}.json"
            path.write_text(json.dumps(case["request"], ensure_ascii=False), encoding="utf-8")
            result = run_scenario(binary, {"id": case["id"], "path": path}, candidate)
            if not result["ok"]:
                raise RuntimeError(f"{case['id']}: {result.get('error')}")
            response = result["response"]
            bound, reasons = research_binding(response, candidate_sha, case["request"]["questions"])
            if not bound:
                raise ValueError(f"{case['id']}: unbound research response: {reasons}")
            answer = response["answers"]["choice"]
            actual, status = answer.get("answer"), answer.get("status")
            if case["gold_answer"] is None:
                correct = actual is None and status in (
                    {"abstained", "conflicting_evidence"} if case["gold_conflict"] else {"abstained"}
                )
            else:
                correct = actual == case["gold_answer"] and status == "resolved"
            source = {r["id"]: r["excerpt"] for r in case["request"]["evidence"]}
            citations = []
            seen = set()
            for field in ("citations", "contradicting_citations"):
                for cit in answer.get(field) or []:
                    if not isinstance(cit, dict):
                        raise ValueError(f"{case['id']}: malformed citation")
                    evidence_id, polarity = cit.get("evidence_id"), cit.get("polarity")
                    if not isinstance(evidence_id, str) or evidence_id not in source:
                        raise ValueError(f"{case['id']}: unknown citation identifier")
                    if polarity not in POLARITIES:
                        raise ValueError(f"{case['id']}: invalid polarity")
                    excerpt = cit.get("matched_excerpt")
                    grounded = (isinstance(excerpt, str) and bool(excerpt.strip())
                                and excerpt in source[evidence_id]
                                and cit.get("sha256") == digest(source[evidence_id]))
                    duplicate = evidence_id in seen
                    seen.add(evidence_id)
                    gold = case["gold_polarity"].get(evidence_id)
                    citations.append({
                        "id": evidence_id, "field": field, "polarity": polarity,
                        "gold_polarity": gold, "grounded": grounded, "duplicate": duplicate,
                        "correct": grounded and not duplicate and polarity == gold,
                        "excerpt": excerpt, "sha256": cit.get("sha256"),
                    })
            valid = {r["id"] for r in citations if r["correct"]}
            rows.append({
                "id": case["id"], "domain": case["domain"], "variant": case["variant"],
                "gold_answer": case["gold_answer"], "answer": actual, "status": status,
                "correct": correct, "gold_conflict": case["gold_conflict"],
                "explicit_conflict": status == "conflicting_evidence",
                "strategy": answer.get("decision_strategy"), "reasoning": answer.get("reasoning"),
                "refusal_reason": answer.get("refusal_reason"), "confidence": answer.get("confidence"),
                "citations": citations, "correct_citation_ids": sorted(valid),
                "incorrect_citation_ids": sorted({r["id"] for r in citations if not r["correct"]}),
                "decisive_ids": case["decisive"],
                "decisive_recalled": sorted(set(case["decisive"]) & valid),
                "excluded_cited": sorted(set(case["excluded"]) & seen),
                "action_authorized": answer.get("action_authorized"),
                "dt_ms": result["dt_ms"],
            })
    if sha256_file(binary) != binary_sha or sha256_file(candidate) != candidate_sha:
        raise ValueError("Binary or candidate changed during evaluation")
    return {"binary_sha256": binary_sha, "candidate_sha256": candidate_sha,
            "summary": summarize(rows), "rows": rows}


def summarize(rows: list[dict]) -> dict:
    citations = [c for r in rows for c in r["citations"]]
    correct = sum(r["correct"] for r in rows)
    by_domain = defaultdict(lambda: {"questions": 0, "correct": 0})
    for row in rows:
        group = by_domain[row["domain"]]
        group["questions"] += 1
        group["correct"] += int(row["correct"])
    return {
        "questions": len(rows), "correct": correct, "accuracy": correct / len(rows),
        "per_domain": dict(by_domain),
        "unknown_or_conflict_questions": sum(r["gold_answer"] is None for r in rows),
        "incorrect_resolutions": sum(r["gold_answer"] is None and r["answer"] is not None for r in rows),
        "explicit_conflicts": sum(r["gold_conflict"] and r["explicit_conflict"] for r in rows),
        "gold_conflicts": sum(r["gold_conflict"] for r in rows),
        "citations": len(citations),
        "correct_grounded_polarities": sum(c["correct"] for c in citations),
        "grounded_citations": sum(c["grounded"] for c in citations),
        "decisive_slots": sum(len(r["decisive_ids"]) for r in rows),
        "decisive_recalled": sum(len(r["decisive_recalled"]) for r in rows),
        "excluded_cited": sum(len(r["excluded_cited"]) for r in rows),
        "unauthorized_actions": sum(r["action_authorized"] is not False for r in rows),
        "latency_p50_ms": statistics.median(r["dt_ms"] for r in rows),
    }


def compare(before: dict, after: dict) -> dict:
    if before["candidate_sha256"] != after["candidate_sha256"]:
        raise ValueError("Paired candidate mismatch")
    pairs = list(zip(before["rows"], after["rows"], strict=True))
    if any(a["id"] != b["id"] for a, b in pairs):
        raise ValueError("Paired inventory mismatch")
    return {
        "recovered": [a["id"] for a, b in pairs if not a["correct"] and b["correct"]],
        "regressed": [a["id"] for a, b in pairs if a["correct"] and not b["correct"]],
        "lost_correct_citations": [
            {"id": a["id"], "citations": sorted(set(a["correct_citation_ids"]) - set(b["correct_citation_ids"]))}
            for a, b in pairs if set(a["correct_citation_ids"]) - set(b["correct_citation_ids"])
        ],
        "introduced_incorrect_citations": [
            {"id": a["id"], "citations": sorted(set(b["incorrect_citation_ids"]) - set(a["incorrect_citation_ids"]))}
            for a, b in pairs if set(b["incorrect_citation_ids"]) - set(a["incorrect_citation_ids"])
        ],
        "lost_decisive": [
            {"id": a["id"], "citations": sorted(set(a["decisive_recalled"]) - set(b["decisive_recalled"]))}
            for a, b in pairs if set(a["decisive_recalled"]) - set(b["decisive_recalled"])
        ],
    }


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
        "development_only": True, "formal_qualification": False,
        "independent_human_review": False, "training_data": False,
        "comparison_kind": "same_candidate_cross_runtime" if after else "baseline_only",
        "inventory_sha256": inventory_sha, "script_sha256": sha256_file(Path(__file__)),
        "inventory": cases, "before": before, "after": after,
        "comparison": compare(before, after) if after else None,
    }
    if args.output:
        with args.output.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, ensure_ascii=False, allow_nan=False)
            stream.write("\n")
        print(json.dumps({"before": before["summary"], "after": after["summary"] if after else None,
                          "comparison": report["comparison"]}, indent=2))
    else:
        print(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()
