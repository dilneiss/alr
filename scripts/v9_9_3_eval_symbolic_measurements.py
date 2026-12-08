#!/usr/bin/env python3
"""Paired authored measurement diagnostic; never qualification or training data."""
import argparse
import hashlib
import json
import tempfile
from collections import Counter
from pathlib import Path

from v9_9_3_eval_decisions_research import run_scenario, research_binding, sha256_file


def inventory():
    # Deliberately separate from the unit-test latency fixtures. All labels
    # follow directly from the stated mathematical relation, not predictions.
    families = [
        ("mass_en", "Mass is", "Weight is", 3, "kilograms", 2999, "grams"),
        ("distance_en", "Distance is", "Height is", 2, "meters", 199, "cm"),
        ("duration_pt", "A duração é", "A latência é", 8, "segundos", 7999, "ms"),
        ("mass_pt", "A massa é", "A carga é", 4, "quilogramas", 3999, "gramas"),
    ]
    for name, subject, foreign, limit, unit, low, low_unit in families:
        lower = f"{subject} <{limit} {unit}"
        upper = f"{subject} ≥{limit} {unit}"
        questions = {
            "noul": {"type": "noul", "proposition": upper},
            "choice": {"type": "choice", "criteria": {"lower": lower, "upper": upper}},
            "score": {"type": "score", "criteria": {"min": 0, "max": 4, "levels": [lower, upper]}},
        }
        for variant, text, relation in [
            ("boundary", f"{subject} {limit} {unit}.", True),
            ("converted_low", f"{subject} {low} {low_unit}.", False),
            ("above", f"{subject} {limit + 1} {unit}.", True),
            ("strict_bound", f"{subject} <{limit} {unit}.", False),
            ("overlap", f"{subject} ≤{limit} {unit}.", None),
            ("question", f"{subject} {limit} {unit}?", None),
            ("foreign", f"{foreign} {limit} {unit}.", None),
        ]:
            yield {
                "id": f"{name}_{variant}",
                "request": {"profile": "balanced", "reference_time": "2026-12-02T00:00:00Z",
                            "evidence": [{"id": "record", "excerpt": text}], "questions": questions},
                "gold": {"noul": "UNKNOWN" if relation is None else "TRUE" if relation else "FALSE",
                         "choice": None if relation is None else "upper" if relation else "lower",
                         "score": None if relation is None else 4 if relation else 0},
            }


def evaluate(binary, candidate, cases):
    candidate_sha = sha256_file(candidate)
    binary_sha = sha256_file(binary)
    rows = []
    with tempfile.TemporaryDirectory(prefix="alr-symbolic-diagnostic-") as tmp:
        path = Path(tmp) / "request.json"
        for case in cases:
            req = case["request"]
            path.write_text(json.dumps(req, ensure_ascii=False), encoding="utf-8")
            result = run_scenario(binary, {"id": case["id"], "path": path}, candidate)
            if not result["ok"]:
                raise RuntimeError(result)
            response = result["response"]
            bound, reasons = research_binding(response, candidate_sha, req["questions"])
            if not bound:
                raise ValueError(reasons)
            for qid, expected in case["gold"].items():
                answer = response["answers"][qid]
                observed = answer["state"] if qid == "noul" else answer["answer"]
                correct = observed == expected
                if qid != "noul" and expected is None:
                    correct = correct and answer["status"] == "abstained"
                elif qid == "score":
                    correct = correct and type(observed) in (int, float) and answer["status"] == "resolved"
                elif qid == "choice":
                    correct = correct and answer["status"] == "resolved"
                polarity = ("contextual" if expected is None or expected == "UNKNOWN" else
                            "contradicting" if qid == "noul" and expected == "FALSE" else "supporting")
                citations = list(answer.get("citations") or []) + list(answer.get("contradicting_citations") or [])
                source = req["evidence"][0]["excerpt"]
                digest = hashlib.sha256(source.encode()).hexdigest()
                grounded = [
                    c.get("evidence_id") == "record"
                    and isinstance(c.get("matched_excerpt"), str)
                    and bool(c["matched_excerpt"].strip())
                    and c["matched_excerpt"] in source
                    and c.get("sha256") == digest
                    for c in citations
                ]
                rows.append(dict(id=f'{case["id"]}/{qid}', primitive=qid, expected=expected,
                                 observed=observed, status=answer["status"], correct=correct,
                                 expected_polarity=polarity, citations=citations,
                                 exact_grounded=sum(grounded), correct_polarity=sum(c["polarity"] == polarity for c in citations),
                                 decisive=polarity != "contextual", decisive_cited=any(c["evidence_id"] == "record" for c in citations),
                                 action_authorized=answer["action_authorized"], strategy=answer["decision_strategy"]))
    if sha256_file(candidate) != candidate_sha or sha256_file(binary) != binary_sha:
        raise ValueError("Artifact changed during evaluation")
    return dict(binary_sha256=binary_sha, candidate_sha256=candidate_sha,
                summary=dict(questions=len(rows), correct=sum(r["correct"] for r in rows),
                             correct_by_primitive=dict(Counter(r["primitive"] for r in rows if r["correct"])),
                             citations=sum(len(r["citations"]) for r in rows), exact_grounded=sum(r["exact_grounded"] for r in rows),
                             correct_polarity=sum(r["correct_polarity"] for r in rows),
                             decisive_slots=sum(r["decisive"] for r in rows),
                             decisive_cited=sum(r["decisive"] and r["decisive_cited"] for r in rows),
                             correct_abstentions=sum(r["correct"] and r["expected_polarity"] == "contextual" for r in rows),
                             expected_abstentions=sum(r["expected_polarity"] == "contextual" for r in rows),
                             unauthorized=sum(r["action_authorized"] for r in rows)), observations=rows)


def main(inventory_builder=inventory, description=__doc__):
    parser = argparse.ArgumentParser(description=description)
    for name in ("before", "after", "candidate", "output"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    if args.output.exists():
        raise ValueError("Refusing overwrite")
    cases = list(inventory_builder())
    before, after = [evaluate(p.resolve(), args.candidate.resolve(), cases) for p in (args.before, args.after)]
    if before["candidate_sha256"] != after["candidate_sha256"]:
        raise ValueError("Paired candidate mismatch")
    pairs = list(zip(before["observations"], after["observations"], strict=True))
    if any((a["id"], a["expected"]) != (b["id"], b["expected"]) for a, b in pairs):
        raise ValueError("Paired inventory mismatch")
    report = dict(development_only=True, formal_qualification=False, independent_review=False,
                  inventory=cases, before=before, after=after,
                  recovered=[a["id"] for a, b in pairs if not a["correct"] and b["correct"]],
                  regressed=[a["id"] for a, b in pairs if a["correct"] and not b["correct"]])
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, ensure_ascii=False)
        stream.write("\n")
    print(json.dumps({"before": before["summary"], "after": after["summary"],
                      "recovered": len(report["recovered"]), "regressed": len(report["regressed"])}, indent=2))


if __name__ == "__main__":
    main()
