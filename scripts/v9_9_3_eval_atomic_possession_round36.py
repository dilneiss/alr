#!/usr/bin/env python3
"""Blind authored round-36 complementary atomic possession diagnostic.

Choice and Score share a new factual inventory. The same cases are evaluated
in both modes as paired engineering diagnostics, not independent datasets.
Golds were authored without inspecting candidate implementation, predictions
or the main benchmark. No training, qualification or sealed partition access.
The Score anchors describe mutually exclusive factual states, not cumulative
levels. All records have explicit common validity intervals at reference time.

For a unique answer, the direct same-subject assertion is supporting;
other subjects and unasserted material are contextual. For an unresolved
answer, citations are contextual relative to the absent selected criterion;
conflict witnesses are also counted separately in decisive recall.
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

    def add(domain, variant, subject, obj, facts, gold, *, negative="has no",
            supporting=(), decisive=(), conflict=False, excluded=(),
            reverse_options=False):
        sid = f"{domain}_{variant}"
        subject_id = subject.lower().replace(" ", "-")
        positive = f"{subject} has a {obj}"
        absence = (f"{subject} does not have a {obj}" if negative == "does not have"
                   else f"{subject} has no {obj}")
        options = [("q7", positive), ("m2", absence)]
        if reverse_options:
            options.reverse()
        evidence = [
            {
                "id": evidence_id,
                "source_type": "audit_report",
                "uri": f"https://alr.example/round36/{sid}/{evidence_id}",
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
        assert gold in (None, "present", "absent")
        assert not conflict or gold is None
        gold_label = {"present": "q7", "absent": "m2", None: None}[gold]
        prompt = (f"Determine which of the stated factual alternatives is established for "
                  f"{subject}. Abstain if the records do not determine a unique alternative.")
        request = {
            "decisionPrompt": prompt,
            "subject": {"id": subject_id, "type": domain, "name": subject},
            "compatibility": "exa_decisions",
            "profile": "balanced",
            "risk_class": "sensitive",
            "reference_time": "2026-12-02T00:00:00Z",
            "evidence": evidence,
            "questions": {"choice": {
                "type": "choice", "instructions": prompt, "criteria": dict(options),
            }},
        }
        cases.append({
            "id": sid, "domain": domain, "variant": variant, "request": request,
            "gold_answer": gold_label, "gold_conflict": conflict,
            "gold_polarity": {r["id"]: "supporting" if r["id"] in supporting else "contextual"
                              for r in evidence if r["id"] not in excluded},
            "decisive": sorted(decisive), "excluded": sorted(excluded),
        })

    s, o = "Loom 812", "shuttle"
    add("textile", "present", s, o, [("a", "Loom 812 has a shuttle.")],
        "present", supporting=["a"], decisive=["a"])
    add("textile", "absent", s, o, [("a", "Loom 812 does not have a shuttle.")],
        "absent", supporting=["a"], decisive=["a"])
    add("textile", "missing", s, o, [("a", "Loom 812 has a treadle.")], None)
    add("textile", "uncertain", s, o, [("a", "Loom 812 may have a shuttle.")], None)
    add("textile", "foreign_text", s, o,
        [("a", "Loom 813 has a shuttle."), ("b", "Loom 812 has no shuttle.")],
        "absent", supporting=["b"], decisive=["b"])
    add("textile", "foreign_text_reversed", s, o,
        [("b", "Loom 812 has no shuttle."), ("a", "Loom 813 has a shuttle.")],
        "absent", supporting=["b"], decisive=["b"], reverse_options=True)

    s, o = "Mixer 924", "dough hook"
    add("bakery", "present", s, o, [("a", "Mixer 924 has a dough hook.")],
        "present", negative="does not have", supporting=["a"], decisive=["a"])
    add("bakery", "absent", s, o, [("a", "Mixer 924 has no dough hook.")],
        "absent", negative="does not have", supporting=["a"], decisive=["a"])
    add("bakery", "conflict", s, o,
        [("a", "Mixer 924 has a dough hook."), ("b", "Mixer 924 has no dough hook.")],
        None, negative="does not have", decisive=["a", "b"], conflict=True)
    add("bakery", "conflict_reversed", s, o,
        [("b", "Mixer 924 has no dough hook."), ("a", "Mixer 924 has a dough hook.")],
        None, negative="does not have", decisive=["a", "b"], conflict=True,
        reverse_options=True)
    add("bakery", "hypothetical", s, o,
        [("a", "If Mixer 924 has a dough hook, the baker can knead bread.")],
        None, negative="does not have")
    add("bakery", "foreign_metadata", s, o,
        [("a", "Mixer 924 has a dough hook."), ("b", "Mixer 924 has a bowl.")],
        None, negative="does not have", excluded=["a"])

    s, o = "Bin 651", "divider"
    add("postal", "present_duplicate_fact", s, o,
        [("a", "Bin 651 has a divider."), ("b", "Bin 651 has a divider.")],
        "present", supporting=["a", "b"], decisive=["a", "b"])
    add("postal", "negative", s, o, [("a", "Bin 651 has no divider.")],
        "absent", supporting=["a"], decisive=["a"], reverse_options=True)
    add("postal", "foreign_only", s, o, [("a", "Bin 652 has no divider.")], None)
    add("postal", "missing_object", s, o,
        [("a", "Bin 651 has no lid."), ("b", "Bin 651 has a label holder.")], None)
    add("postal", "uncertain_negative", s, o,
        [("a", "It is unclear whether Bin 651 has no divider.")], None)
    add("postal", "same_subject_other_object", s, o,
        [("a", "Bin 651 has a divider."), ("b", "Bin 651 has no lid.")],
        "present", supporting=["a"], decisive=["a"])

    s, o = "Groomer 736", "tiller"
    add("snow", "present", s, o, [("a", "Groomer 736 has a tiller.")],
        "present", negative="does not have", supporting=["a"], decisive=["a"],
        reverse_options=True)
    add("snow", "absent", s, o, [("a", "Groomer 736 does not have a tiller.")],
        "absent", negative="does not have", supporting=["a"], decisive=["a"])
    add("snow", "foreign_conflict_control", s, o,
        [("a", "Groomer 736 has a tiller."), ("b", "Groomer 737 has no tiller.")],
        "present", negative="does not have", supporting=["a"], decisive=["a"])
    add("snow", "foreign_conflict_control_reversed", s, o,
        [("b", "Groomer 737 has no tiller."), ("a", "Groomer 736 has a tiller.")],
        "present", negative="does not have", supporting=["a"], decisive=["a"],
        reverse_options=True)
    add("snow", "question", s, o, [("a", "Does Groomer 736 have a tiller?")],
        None, negative="does not have")
    add("snow", "future", s, o,
        [("a", "Groomer 736 will have a tiller after the winter upgrade.")],
        None, negative="does not have")
    assert len(cases) == 24 and len({c["id"] for c in cases}) == 24
    return cases


def score_inventory(cases: list[dict]) -> list[dict]:
    result = copy.deepcopy(cases)
    for case in result:
        # Retain the question key expected by the existing measurement harness.
        # Reverse anchor assignment when the Choice alternative order is reversed.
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
    return digest(json.dumps(inventories, sort_keys=True, ensure_ascii=False,
                             separators=(",", ":")))


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path)
    parser.add_argument("--after", type=Path)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--freeze-only", action="store_true",
                        help="Print the gold inventory digest without executing any binary.")
    args = parser.parse_args()
    choice = inventory()
    inventories = {"choice": choice, "score": score_inventory(choice)}
    frozen = inventory_digest(inventories)
    if args.freeze_only:
        print(json.dumps({"cases_per_primitive": len(choice),
                          "inventory_sha256": frozen}, indent=2))
        return
    if not args.before or not args.candidate:
        parser.error("--before and --candidate are required unless --freeze-only is used")
    if args.output and args.output.exists():
        parser.error("Refusing to overwrite an existing report")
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
    # Both primitives must refer to the identical runtime and candidate bytes.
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
