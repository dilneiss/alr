#!/usr/bin/env python3
"""Supplement paired Decisions research comparisons with citation retention.

Development diagnostic only; does not modify qualification or acceptance gates.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from collections import Counter
from pathlib import Path
from v9_9_2_eval_decisions import norm

POLARITIES = {"supporting", "contradicting", "contextual", "conflicting"}


def index(rows):
    result = {}
    for row in rows:
        key = row["id"]
        if not isinstance(key, str) or not key or key in result:
            raise ValueError("missing or duplicate observation identity")
        result[key] = row
    return result


def citation_snapshot(part):
    obs = part["observations"]
    answers, citations, spans, evidence, actions = (
        index(obs[k]) for k in ("D01", "D02", "D04", "D03", "D09")
    )
    if citations.keys() != spans.keys() or not (answers.keys() == evidence.keys() == actions.keys()):
        raise ValueError("inconsistent observation inventories")
    by_question = {key: [] for key in answers}
    valid, ungrounded = set(), set()
    grounded_count = 0
    exact_grounded_count = 0
    correct_polarity_count = 0
    for key, row in citations.items():
        qid, eid = row["question_id"], row["evidence_id"]
        span = spans[key]
        if qid not in answers or key != f"{qid}/{eid}" or (qid, eid) != (span["question_id"], span["evidence_id"]):
            raise ValueError(f"citation identity mismatch: {key}")
        by_question[qid].append(eid)
        source, excerpt = span["source_excerpt"], span["matched_excerpt"]
        digest_matches = (isinstance(source, str)
                          and hashlib.sha256(source.encode()).hexdigest() == span["source_sha256"])
        grounded = (digest_matches and isinstance(excerpt, str) and bool(excerpt.strip())
                    and norm(excerpt) in norm(source))
        exact_grounded = (digest_matches and isinstance(excerpt, str) and bool(excerpt.strip())
                          and excerpt in source)
        if (type(span["exact_grounded"]) is not bool
                or span["exact_grounded"] is not exact_grounded
                or type(row.get("grounded")) is not bool
                or row["grounded"] is not grounded):
            raise ValueError(f"grounding observation mismatch: {key}")
        if row["gold_polarity"] in POLARITIES and row["gold_polarity"] == row["polarity"]:
            correct_polarity_count += 1
        grounded_count += int(grounded)
        exact_grounded_count += int(exact_grounded)
        if not (grounded and exact_grounded):
            ungrounded.add(key)
        elif row["gold_polarity"] in POLARITIES and row["gold_polarity"] == row["polarity"]:
            valid.add(key)
    decisive, unauthorized = set(), set()
    for qid, row in answers.items():
        if sorted(by_question[qid]) != sorted(row["cited_evidence_ids"]) or set(by_question[qid]) != set(evidence[qid]["cited_evidence_ids"]):
            raise ValueError(f"citation inventory mismatch: {qid}")
        decisive.update((qid, eid) for eid in set(evidence[qid]["decisive_evidence_ids"]) & set(by_question[qid]))
        if row["action_authorized"] is not False or actions[qid]["action_authorized"] is not False:
            unauthorized.add(qid)
    if len(citations) != part["citations"] or exact_grounded_count != part["exact_grounded_citations"] or len(decisive) != part["decisive_evidence_slots_recalled"]:
        raise ValueError("citation aggregates disagree with observations")
    if (grounded_count != part["grounded_citations"]
            or correct_polarity_count != part["correct_polarities"]
            or len(unauthorized) != part["unauthorized_actions"]):
        raise ValueError("grounding, polarity, or authorization aggregates disagree with observations")
    return answers, citations, spans, valid, ungrounded, decisive, unauthorized


def audit(before, after):
    a0, c0, s0, valid0, _, d0, _ = citation_snapshot(before)
    a1, c1, s1, valid1, ungrounded, d1, unauthorized = citation_snapshot(after)
    if a0.keys() != a1.keys():
        raise ValueError("question inventory mismatch")
    for key in a0:
        left, right = a0[key], a1[key]
        if (left["primitive"] != right["primitive"]
                or json.dumps(left["gold_answer"], sort_keys=True, ensure_ascii=False)
                != json.dumps(right["gold_answer"], sort_keys=True, ensure_ascii=False)
                or left["question_id"] != right["question_id"]):
            raise ValueError(f"answer gold inventory mismatch: {key}")
    for key in c0.keys() & c1.keys():
        # The emitted excerpt and digest are predictions, not immutable gold.
        immutable_span = ("question_id", "evidence_id", "source_excerpt")
        if (c0[key]["gold_polarity"] != c1[key]["gold_polarity"]
                or any(s0[key][field] != s1[key][field] for field in immutable_span)):
            raise ValueError(f"citation gold/source mismatch: {key}")
    changed_valid_spans = sorted(
        key for key in valid0 & valid1
        if s0[key]["matched_excerpt"] != s1[key]["matched_excerpt"]
    )
    lost = valid0 - valid1
    # A newly emitted incorrect citation is a regression even when all
    # previously correct citations remain present. Existing errors are
    # tracked separately so unchanged baselines can still pass retention.
    introduced_errors = (set(c1) - valid1) - (set(c0) - valid0)
    changed_incorrect = sorted(
        key for key in c0.keys() & c1.keys()
        if key not in valid0 and key not in valid1
        and c0[key]["polarity"] != c1[key]["polarity"]
    )
    regressed = sorted(key for key in a0 if a0[key]["correct"] and not a1[key]["correct"])
    reasons = Counter("missing" if key not in c1 else "not_exact_grounded" if key in ungrounded else "wrong_polarity" for key in lost)
    return {
        "development_only": True,
        "formal_qualification": False,
        "regressed_answers": regressed,
        "correct_grounded_citations_before": len(valid0),
        "correct_grounded_citations_after": len(valid1),
        "lost_correct_citation_ids": sorted(lost),
        "lost_correct_citation_reasons": dict(reasons),
        "lost_on_retained_correct_answers": sorted(key for key in lost if a0[c0[key]["question_id"]]["correct"] and a1[c0[key]["question_id"]]["correct"]),
        "gained_correct_citation_ids": sorted(valid1 - valid0),
        "incorrect_citations_before": len(set(c0) - valid0),
        "incorrect_citations_after": len(set(c1) - valid1),
        "introduced_incorrect_citation_ids": sorted(introduced_errors),
        "changed_incorrect_citation_ids": changed_incorrect,
        "changed_valid_spans_requiring_review": changed_valid_spans,
        "lost_decisive_evidence": sorted(d0 - d1),
        "gained_decisive_evidence": sorted(d1 - d0),
        "ungrounded_after": sorted(ungrounded),
        "unauthorized_after": sorted(unauthorized),
        "strict_retention_observed": not (regressed or lost or introduced_errors or changed_incorrect or changed_valid_spans or d0 - d1 or ungrounded or unauthorized),
    }


def main():
    from v9_9_3_compare_decisions import compare

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--partition", default="regression")
    parser.add_argument("--candidate-pair", nargs=2)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    raw0, raw1 = args.before.read_bytes(), args.after.read_bytes()
    before, after = json.loads(raw0), json.loads(raw1)
    comparison = compare(before, after, args.partition, candidate_pair=tuple(args.candidate_pair) if args.candidate_pair else None)
    result = audit(before["partitions"][args.partition], after["partitions"][args.partition])
    result.update(before_report_sha256=hashlib.sha256(raw0).hexdigest(), after_report_sha256=hashlib.sha256(raw1).hexdigest(), paired_comparison=comparison)
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(result, stream, indent=2)
        stream.write("\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
