#!/usr/bin/env python3
"""Blind authored development inventory for exhaustive conditional actions.

The two alternatives encode complementary observations and distinct actions.
A rule is not evidence that its condition occurred; only a complete factual
observation about the identified subject can establish applicability. The
gold action is selected by its observed condition, and no action is executed
or authorized. Choice and Score share the same authored inventory; the Score
anchors are mutually exclusive, not cumulative. This is neither training
data nor formal qualification evidence.

Citation gold treats the observation establishing applicability as supporting,
unasserted or foreign textual observations as contextual, and foreign
metadata records as excluded. When no alternative is established, there is
no selected criterion; citations are contextual, with explicit conflict
witnesses separately counted in decisive recall.
"""
from __future__ import annotations

import argparse
import copy
import json
from pathlib import Path

from v9_9_3_eval_policy_applicability_round34 import compare, digest, evaluate
from v9_9_3_eval_decisions_research import sha256_file


def inventory() -> list[dict]:
    cases = []

    def add(domain, variant, subject, conditions, actions, facts, gold, *,
            style="if", supporting=(), decisive=(), conflict=False,
            excluded=(), reverse=False):
        sid = f"{domain}_{variant}"
        subject_id = subject.lower().replace(" ", "-")
        assert len(conditions) == len(actions) == 2
        assert conditions[0] != conditions[1] and actions[0] != actions[1]
        if style == "if":
            descriptions = [f"If {condition}, then {action}."
                            for condition, action in zip(conditions, actions)]
        else:
            assert style == "when"
            descriptions = [f"{action[0].upper()}{action[1:]} when {condition}."
                            for condition, action in zip(conditions, actions)]
        pairs = list(zip(("n7", "v3"), descriptions))
        if reverse:
            pairs.reverse()
        evidence = [
            {
                "id": evidence_id,
                "source_type": "audit_report",
                "uri": f"https://alr.example/round38/{sid}/{evidence_id}",
                "excerpt": excerpt,
                "subject_id": "foreign-subject" if evidence_id in excluded else subject_id,
                "trust_tier": "unverified",
                "published_at": "2026-11-01T00:00:00Z",
                "retrieved_at": "2026-11-02T00:00:00Z",
                "valid_from": "2026-11-01T00:00:00Z",
                "valid_until": "2027-01-01T00:00:00Z",
            }
            for evidence_id, excerpt in facts
        ]
        ids = {r["id"] for r in evidence}
        assert len(ids) == len(evidence)
        assert set(supporting) <= set(decisive) <= ids - set(excluded)
        assert set(excluded) <= ids
        assert gold in (None, 0, 1)
        assert not conflict or gold is None
        prompt = (f"Which of these conditional action alternatives applies to {subject}? "
                  "Select only a uniquely established condition. Abstain when observations "
                  "are missing, uncertain or conflicting.")
        request = {
            "decisionPrompt": prompt,
            "subject": {"id": subject_id, "type": domain, "name": subject},
            "compatibility": "exa_decisions",
            "profile": "balanced",
            "risk_class": "sensitive",
            "reference_time": "2026-12-02T00:00:00Z",
            "evidence": evidence,
            "questions": {"choice": {
                "type": "choice", "instructions": prompt, "criteria": dict(pairs),
            }},
        }
        cases.append({
            "id": sid, "domain": domain, "variant": variant, "request": request,
            "gold_answer": None if gold is None else ("n7", "v3")[gold],
            "gold_conflict": conflict,
            "gold_polarity": {r["id"]: "supporting" if r["id"] in supporting else "contextual"
                              for r in evidence if r["id"] not in excluded},
            "decisive": sorted(decisive), "excluded": sorted(excluded),
        })

    # Explicit exhaustive opposite observations, no inferred antecedents.
    s = "Parcel locker 182"
    c = (f"{s} is locked", f"{s} is unlocked")
    a = ("dispatch the key attendant", "schedule parcel collection")
    add("parcel_lockers", "locked", s, c, a,
        [("a", "Parcel locker 182 is locked.")], 0, supporting=["a"], decisive=["a"])
    add("parcel_lockers", "unlocked", s, c, a,
        [("a", "Parcel locker 182 is unlocked.")], 1, supporting=["a"], decisive=["a"])
    add("parcel_lockers", "missing", s, c, a,
        [("a", "Parcel locker 182 is painted blue.")], None)
    add("parcel_lockers", "uncertain", s, c, a,
        [("a", "Parcel locker 182 may be locked.")], None)
    add("parcel_lockers", "foreign_text", s, c, a,
        [("a", "Parcel locker 183 is locked."), ("b", "Parcel locker 182 is unlocked.")],
        1, supporting=["b"], decisive=["b"])
    add("parcel_lockers", "foreign_text_reversed", s, c, a,
        [("b", "Parcel locker 182 is unlocked."), ("a", "Parcel locker 183 is locked.")],
        1, supporting=["b"], decisive=["b"], reverse=True)

    s = "Hatch 267"
    c = (f"{s} is open", f"{s} is closed")
    a = ("schedule a ventilation check", "record the enclosure as sealed")
    add("apiary", "open", s, c, a, [("a", "Hatch 267 is open.")], 0,
        style="when", supporting=["a"], decisive=["a"])
    add("apiary", "closed", s, c, a, [("a", "Hatch 267 is closed.")], 1,
        style="when", supporting=["a"], decisive=["a"], reverse=True)
    add("apiary", "conflict", s, c, a,
        [("a", "Hatch 267 is open."), ("b", "Hatch 267 is closed.")], None,
        style="when", decisive=["a", "b"], conflict=True)
    add("apiary", "conflict_reversed", s, c, a,
        [("b", "Hatch 267 is closed."), ("a", "Hatch 267 is open.")], None,
        style="when", decisive=["a", "b"], conflict=True, reverse=True)
    add("apiary", "hypothetical", s, c, a,
        [("a", "If Hatch 267 is open, fresh air can enter the hive.")], None, style="when")
    add("apiary", "foreign_metadata", s, c, a,
        [("a", "Hatch 267 is open."), ("b", "Hatch 267 has a brass hinge.")],
        None, style="when", excluded=["a"])

    s = "Dock 394"
    c = (f"{s} is occupied", f"{s} is vacant")
    a = ("dispatch a bicycle collection team", "list the dock for returns")
    add("cycle_rental", "occupied", s, c, a,
        [("a", "Dock 394 is occupied.")], 0, supporting=["a"], decisive=["a"])
    add("cycle_rental", "vacant", s, c, a,
        [("a", "Dock 394 is vacant.")], 1, supporting=["a"], decisive=["a"])
    add("cycle_rental", "foreign_only", s, c, a,
        [("a", "Dock 395 is vacant.")], None)
    add("cycle_rental", "uncertain_negative", s, c, a,
        [("a", "It is unclear whether Dock 394 is vacant.")], None)
    add("cycle_rental", "unrelated_property", s, c, a,
        [("a", "Dock 394 is occupied."), ("b", "Dock 394 is scratched.")],
        0, supporting=["a"], decisive=["a"])
    add("cycle_rental", "future", s, c, a,
        [("a", "Dock 394 will be vacant after tomorrow's collection.")], None)

    # Explicit grammatical negation (rather than relying only on antonyms).
    s = "Scanner 586"
    c = (f"{s} is online", f"{s} is not online")
    a = ("assign a scanning batch", "send the unit for connectivity diagnosis")
    add("digitization", "online", s, c, a,
        [("a", "Scanner 586 is online.")], 0, style="when",
        supporting=["a"], decisive=["a"], reverse=True)
    add("digitization", "not_online", s, c, a,
        [("a", "Scanner 586 is not online.")], 1, style="when",
        supporting=["a"], decisive=["a"])
    add("digitization", "foreign_conflict", s, c, a,
        [("a", "Scanner 586 is online."), ("b", "Scanner 587 is not online.")],
        0, style="when", supporting=["a"], decisive=["a"])
    add("digitization", "foreign_conflict_reversed", s, c, a,
        [("b", "Scanner 587 is not online."), ("a", "Scanner 586 is online.")],
        0, style="when", supporting=["a"], decisive=["a"], reverse=True)
    add("digitization", "question", s, c, a,
        [("a", "Is Scanner 586 online?")], None, style="when")
    add("digitization", "rule_only", s, c, a,
        [("a", "Assign a scanning batch when Scanner 586 is online.")],
        None, style="when")

    assert len(cases) == 24 and len({c["id"] for c in cases}) == 24
    return cases


def score_inventory(cases: list[dict]) -> list[dict]:
    result = copy.deepcopy(cases)
    for case in result:
        question = case["request"]["questions"]["choice"]
        criteria = question["criteria"]
        labels = list(criteria)
        question["type"] = "score"
        question["criteria"] = {
            "min": 0, "max": 1,
            "levels": [{"description": criteria[label], "value": i}
                       for i, label in enumerate(labels)],
        }
        if case["gold_answer"] is not None:
            case["gold_answer"] = labels.index(case["gold_answer"])
    return result


def inventory_digest(inventories: dict) -> str:
    # Choice mapping order is significant for the reorder controls. Score
    # levels are already ordered lists; retain explicit Choice key order too.
    orders = [[case["id"], list(case["request"]["questions"]["choice"]["criteria"])]
              for case in inventories["choice"]]
    return digest(json.dumps({"inventories": inventories, "choice_orders": orders},
                             sort_keys=True, ensure_ascii=False, separators=(",", ":")))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path)
    parser.add_argument("--after", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--freeze-only", action="store_true")
    args = parser.parse_args()
    choice = inventory()
    inventories = {"choice": choice, "score": score_inventory(choice)}
    frozen = inventory_digest(inventories)
    if args.freeze_only:
        print(json.dumps({"cases_per_primitive": len(choice), "inventory_sha256": frozen,
                          "script_sha256": sha256_file(Path(__file__))}, indent=2))
        return
    if not args.before or not args.candidate:
        parser.error("--before and --candidate are required unless --freeze-only is used")
    if args.output and args.output.exists():
        parser.error("Refusing to overwrite existing report")
    report = {
        "development_only": True, "formal_qualification": False,
        "independent_human_review": False, "training_data": False,
        "shared_choice_score_inventory": True,
        "comparison_kind": "same_candidate_cross_runtime" if args.after else "baseline_only",
        "inventory_sha256": frozen, "script_sha256": sha256_file(Path(__file__)),
        "harness_sha256": sha256_file(Path(__file__).with_name(
            "v9_9_3_eval_policy_applicability_round34.py")),
        "inventories": inventories, "results": {},
    }
    candidate = args.candidate.resolve()
    for primitive, cases in inventories.items():
        before = evaluate(args.before.resolve(), candidate, cases)
        after = evaluate(args.after.resolve(), candidate, cases) if args.after else None
        report["results"][primitive] = {
            "before": before, "after": after,
            "comparison": compare(before, after) if after else None,
        }
    for phase in ("before", "after"):
        a, b = (report["results"][kind][phase] for kind in ("choice", "score"))
        if a is not None and any(a[key] != b[key] for key in ("binary_sha256", "candidate_sha256")):
            raise ValueError(f"{phase}: primitive runtime identity mismatch")
    if args.output:
        with args.output.open("x", encoding="utf-8") as stream:
            json.dump(report, stream, indent=2, ensure_ascii=False, allow_nan=False)
            stream.write("\n")
        print(json.dumps({kind: {"before": row["before"]["summary"],
                                "after": row["after"]["summary"] if row["after"] else None,
                                "comparison": row["comparison"]}
                          for kind, row in report["results"].items()}, indent=2))
    else:
        print(json.dumps(report, indent=2, ensure_ascii=False, allow_nan=False))


if __name__ == "__main__":
    main()

