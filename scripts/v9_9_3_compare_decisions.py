#!/usr/bin/env python3
"""Compare paired Decisions research runs without changing acceptance policy.

Only runs of the same frozen candidate and the same question/gold inventory
are comparable. The report is a development diagnostic, never qualification.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
from collections import Counter
from pathlib import Path


def indexed(rows: list[dict], name: str) -> dict[str, dict]:
    result = {}
    for row in rows:
        key = row.get("id")
        if not isinstance(key, str) or not key or key in result:
            raise ValueError(f"{name}: missing or duplicate observation identity")
        result[key] = row
    return result


def partition(report: dict, name: str) -> tuple[dict, dict, dict]:
    if report.get("candidate_binding") != "verified" or not report.get("development_only"):
        raise ValueError("a verified research run is required")
    part = report["partitions"][name]
    if part.get("candidate_binding_verified") is not True or part.get("failures"):
        raise ValueError("incomplete or unbound partition")
    answers = indexed(part["observations"]["D01"], "answers")
    decisive = indexed(part["observations"]["D03"], "decisive evidence")
    if not answers or len(answers) != part["questions"] or answers.keys() != decisive.keys():
        raise ValueError("incomplete paired question inventory")
    if any(type(row.get("correct")) is not bool for row in answers.values()):
        raise ValueError("invalid answer correctness observation")
    if sum(row["correct"] for row in answers.values()) != part["correct_answers"]:
        raise ValueError("answer aggregate disagrees with observations")
    return part, answers, decisive


def noul_outcome(row: dict) -> str:
    """Separate wrong committed decisions from unresolved expected decisions."""
    gold, state = row["gold_answer"], row["predicted_state"]
    if type(gold) is bool:
        expected = "TRUE" if gold else "FALSE"
    elif gold == "UNKNOWN":
        expected = "UNKNOWN"
    else:
        raise ValueError(f"unsupported Noul gold state: {row['id']}")
    if state not in ("TRUE", "FALSE", "UNKNOWN", "CONFLICTING_EVIDENCE"):
        raise ValueError(f"invalid Noul predicted state: {row['id']}")
    if state == expected:
        return f"correct_{state.lower()}"
    if state == "CONFLICTING_EVIDENCE":
        return "unexpected_conflict"
    if expected == "UNKNOWN":
        return f"unsupported_{state.lower()}"
    if state == "UNKNOWN":
        return f"missed_{expected.lower()}"
    return "false_positive" if state == "TRUE" else "false_negative"


def score_metrics(rows: dict[str, dict]) -> dict | None:
    """Descriptive numeric error; never changes exact answer correctness."""
    selected = [row for row in rows.values() if row["primitive"] == "score"]
    if not selected:
        return None

    def summarize(items: list[dict]) -> dict:
        errors = []
        signed = []
        for row in items:
            gold, predicted = row.get("gold_answer"), row.get("answer")
            if isinstance(gold, bool) or not isinstance(gold, (int, float)) or not math.isfinite(gold):
                raise ValueError(f"invalid numeric Score observation: {row['id']}")
            if predicted is None:
                continue
            if (isinstance(predicted, bool) or not isinstance(predicted, (int, float))
                    or not math.isfinite(predicted)):
                raise ValueError(f"invalid numeric Score prediction: {row['id']}")
            signed_error = float(predicted) - float(gold)
            signed.append(signed_error)
            errors.append(abs(signed_error))
        resolved = len(errors)
        return {
            "questions": len(items),
            "resolved": resolved,
            "abstained": len(items) - resolved,
            "coverage": resolved / len(items),
            "exact_correct": sum(row["correct"] is True for row in items),
            "mae": sum(errors) / resolved if resolved else None,
            "mean_signed_error": sum(signed) / resolved if resolved else None,
            "within_0_001": sum(error <= 0.001 + 1e-11 for error in errors),
            "within_0_01": sum(error <= 0.01 + 1e-11 for error in errors),
            "within_0_1": sum(error <= 0.1 + 1e-11 for error in errors),
        }

    by_family: dict[str, list[dict]] = {}
    for row in selected:
        scenario_id = row.get("scenario_id", "")
        parts = scenario_id.split("_")
        family = parts[1] if len(parts) > 2 and parts[0] == "v99" else "unknown"
        by_family.setdefault(family, []).append(row)
    return {
        "overall": summarize(selected),
        "by_family": {family: summarize(items) for family, items in sorted(by_family.items())},
        "note": "Descriptive numeric distance only; exact correctness remains unchanged.",
    }


def compare(before: dict, after: dict, name: str = "regression", *, candidate_pair: tuple[str, str] | None = None) -> dict:
    candidate = before["candidate"]["sha256"]
    other = after["candidate"]["sha256"]
    if candidate_pair is None and (not candidate or candidate != other):
        raise ValueError("candidate digest mismatch")
    if candidate_pair is not None:
        if candidate_pair != (candidate, other) or candidate == other or not all(len(s) == 64 and all(c in '0123456789abcdef' for c in s) for s in candidate_pair):
            raise ValueError("explicit candidate pair mismatch")
        for left, right, label in [(before.get("executable", {}).get("sha256"), after.get("executable", {}).get("sha256"), "executable"), (before.get("source_snapshot_at_execution"), after.get("source_snapshot_at_execution"), "source snapshot")]:
            if not isinstance(left, str) or len(left) != 64 or left != right:
                raise ValueError(f"cross-candidate comparison requires identical {label}")
    p0, a0, d0 = partition(before, name)
    p1, a1, d1 = partition(after, name)
    if a0.keys() != a1.keys():
        raise ValueError("question inventory mismatch")
    outcomes: Counter = Counter()
    by_primitive: dict[str, Counter] = {}
    recovered, regressed = [], []
    changed_states: Counter = Counter()
    evidence_by_transition: dict[str, dict] = {}
    noul_before: Counter = Counter()
    noul_after: Counter = Counter()
    noul_transitions: Counter = Counter()
    noul_unknown_total = 0
    noul_unknown_correct_before = 0
    noul_unknown_correct_after = 0
    noul_unknown_regressed: list[str] = []
    noul_unknown_recovered: list[str] = []
    score_worsened: list[str] = []
    score_improved: list[str] = []
    score_lost_resolution: list[str] = []
    score_gained_resolution: list[str] = []
    for key in sorted(a0):
        left, right = a0[key], a1[key]
        if (left["primitive"] != right["primitive"]
                or json.dumps(left["gold_answer"], sort_keys=True) != json.dumps(right["gold_answer"], sort_keys=True)
                or set(d0[key]["decisive_evidence_ids"]) != set(d1[key]["decisive_evidence_ids"])):
            raise ValueError(f"gold inventory mismatch: {key}")
        transition = ("correct" if left["correct"] else "incorrect") + "_to_" + ("correct" if right["correct"] else "incorrect")
        outcomes[transition] += 1
        by_primitive.setdefault(left["primitive"], Counter())[transition] += 1
        if left["primitive"] == "noul":
            old, new = noul_outcome(left), noul_outcome(right)
            noul_before[old] += 1
            noul_after[new] += 1
            noul_transitions[f"{old} -> {new}"] += 1
            if left["gold_answer"] == "UNKNOWN":
                old_unknown = left["predicted_state"] == "UNKNOWN"
                new_unknown = right["predicted_state"] == "UNKNOWN"
                noul_unknown_total += 1
                noul_unknown_correct_before += int(old_unknown)
                noul_unknown_correct_after += int(new_unknown)
                if old_unknown and not new_unknown:
                    noul_unknown_regressed.append(key)
                elif not old_unknown and new_unknown:
                    noul_unknown_recovered.append(key)
        if left["primitive"] == "score":
            old_answer, new_answer = left.get("answer"), right.get("answer")
            if old_answer is not None and new_answer is None:
                score_lost_resolution.append(key)
            elif old_answer is None and new_answer is not None:
                score_gained_resolution.append(key)
            elif old_answer is not None and new_answer is not None:
                gold = left["gold_answer"]
                old_error = abs(float(old_answer) - float(gold))
                new_error = abs(float(new_answer) - float(gold))
                if new_error > old_error + 1e-11:
                    score_worsened.append(key)
                elif old_error > new_error + 1e-11:
                    score_improved.append(key)
        gold_evidence = set(d0[key]["decisive_evidence_ids"])
        before_found = gold_evidence & set(d0[key]["cited_evidence_ids"])
        after_found = gold_evidence & set(d1[key]["cited_evidence_ids"])
        evidence = evidence_by_transition.setdefault(transition, {
            "questions": 0, "slots": 0, "before_found": 0,
            "after_found": 0, "lost": 0, "gained": 0,
        })
        evidence["questions"] += 1
        evidence["slots"] += len(gold_evidence)
        evidence["before_found"] += len(before_found)
        evidence["after_found"] += len(after_found)
        evidence["lost"] += len(before_found - after_found)
        evidence["gained"] += len(after_found - before_found)
        if transition == "incorrect_to_correct":
            recovered.append(key)
        elif transition == "correct_to_incorrect":
            regressed.append(key)
        if left["predicted_state"] != right["predicted_state"]:
            changed_states[f"{left['predicted_state']} -> {right['predicted_state']}"] += 1
    def recall(rows: dict) -> tuple[int, int]:
        slots = sum(len(set(row["decisive_evidence_ids"])) for row in rows.values())
        found = sum(len(set(row["decisive_evidence_ids"]) & set(row["cited_evidence_ids"])) for row in rows.values())
        return found, slots
    found0, slots0 = recall(d0)
    found1, slots1 = recall(d1)
    score_before = score_metrics(a0)
    score_after = score_metrics(a1)
    result = {
        "schema": 1,
        "development_only": True,
        "formal_qualification": False,
        "candidate_sha256": candidate,
        "partition": name,
        "questions": len(a0),
        "answer_transitions": dict(outcomes),
        "per_primitive": {key: dict(value) for key, value in sorted(by_primitive.items())},
        "recovered_question_ids": recovered,
        "regressed_question_ids": regressed,
        "changed_noul_states": dict(changed_states),
        "noul_outcomes": {"before": dict(noul_before), "after": dict(noul_after),
                          "transitions": dict(noul_transitions)},
        "noul_unknown_retention": {
            "gold_unknown_questions": noul_unknown_total,
            "correct_before": noul_unknown_correct_before,
            "correct_after": noul_unknown_correct_after,
            "regressed_question_ids": noul_unknown_regressed,
            "recovered_question_ids": noul_unknown_recovered,
            "strict_retention_observed": not noul_unknown_regressed,
        },
        "decisive_evidence": {"before": {"found": found0, "slots": slots0}, "after": {"found": found1, "slots": slots1}},
        "decisive_evidence_by_answer_transition": evidence_by_transition,
        "answer_correct": {"before": p0["correct_answers"], "after": p1["correct_answers"]},
        "score_error_metrics": {"before": score_before, "after": score_after},
        "score_paired_retention": {
            "worsened_question_ids": score_worsened,
            "improved_question_ids": score_improved,
            "lost_resolution_question_ids": score_lost_resolution,
            "gained_resolution_question_ids": score_gained_resolution,
            "strict_retention_observed": not (score_worsened or score_lost_resolution),
        },
    }
    if candidate_pair is not None:
        result.update({"comparison_kind": "cross_candidate_same_runtime", "before_candidate_sha256": candidate, "after_candidate_sha256": other, "executable_sha256": before["executable"]["sha256"], "source_snapshot_sha256": before["source_snapshot_at_execution"]})
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--partition", default="regression")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--candidate-pair", nargs=2, metavar=("BASE_SHA256", "NEW_SHA256"), help="Explicitly compare two verified candidates on an identical executable and source snapshot")
    args = parser.parse_args()
    raw_before, raw_after = args.before.read_bytes(), args.after.read_bytes()
    result = compare(json.loads(raw_before), json.loads(raw_after), args.partition, candidate_pair=tuple(args.candidate_pair) if args.candidate_pair else None)
    result["before_report_sha256"] = hashlib.sha256(raw_before).hexdigest()
    result["after_report_sha256"] = hashlib.sha256(raw_after).hexdigest()
    payload = json.dumps(result, indent=2) + "\n"
    if args.output:
        with args.output.open("x", encoding="utf-8", newline="\n") as file:
            file.write(payload)
    print(payload, end="")


if __name__ == "__main__":
    main()
