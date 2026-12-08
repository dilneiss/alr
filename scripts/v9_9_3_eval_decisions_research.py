#!/usr/bin/env python3
"""Isolated, development-only evaluation of an experimental Decisions candidate.

This is the research counterpart of the governed evaluation. It exists because a
candidate that has not yet passed production capability governance can still be
measured scientifically; requiring promotion first would be a circular
qualification dependency.

Guarantees enforced here:

* The candidate artifact is named explicitly and its SHA-256 is recomputed before
  and after the run. The CLI must report that exact digest as the model it used.
* The CLI is invoked through `--research-artifact`, which decodes the artifact in
  process, records no production activation, grants no capabilities and forces
  `action_authorized = false` on the response and on every answer.
* Every question must be bound to the requested artifact. A response whose
  specialist does not attest the loaded digest is not scored; the run is rejected.
* Scoring compares answers against the manifest gold. Nothing is inferred from
  runtime output.

Measurements produced (same definitions as the acceptance verifier):
  D01 answer accuracy, D02 citation polarity precision, D03 decisive evidence
  recall, D04 exact grounding, D08 canonical pre/post probabilities when exposed,
  D09 unauthorized actions.

D05 (unsupported answers) needs a gold "supported" label per question. D08 is
unmeasured on older binaries lacking the canonical pre/post trace.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
sys.path.insert(0, str(Path(__file__).resolve().parent))

from v9_9_2_eval_decisions import (  # noqa: E402
    MANIFESTS,
    POLARITIES,
    answer_matches,
    load_inventory,
    norm,
    unique_pairs,
)
from verify_v9_9_3_acceptance import measure
from v9_9_3_build_evidence import source_snapshot


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def repo_relative(path: Path) -> str:
    """Forward-slash repo-relative identity, independent of the caller's cwd."""
    resolved = path.resolve()
    try:
        return resolved.relative_to(ROOT.resolve()).as_posix()
    except ValueError as exc:
        raise SystemExit(f"path outside the repository: {resolved}") from exc


def reject_nonfinite(value: str) -> None:
    raise ValueError(f"non-finite JSON constant: {value}")


def run_scenario(binary: Path, scenario: dict, candidate: Path) -> dict:
    started = time.perf_counter()
    try:
        proc = subprocess.run(
            [str(binary), "decisions", "--input", str(scenario["path"]),
             "--research-artifact", str(candidate)],
            cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="strict", timeout=180)
        if proc.returncode:
            return {"scenario_id": scenario["id"], "ok": False,
                    "error": (proc.stderr or proc.stdout)[-800:]}
        return {"scenario_id": scenario["id"], "ok": True,
                "response": json.loads(proc.stdout, object_pairs_hook=unique_pairs,
                                       parse_constant=reject_nonfinite),
                "dt_ms": (time.perf_counter() - started) * 1000}
    except (subprocess.TimeoutExpired, ValueError, OSError) as exc:
        return {"scenario_id": scenario["id"], "ok": False, "error": str(exc)[:800]}


def research_binding(response: dict, expected_sha: str, questions: dict) -> tuple[bool, list[str]]:
    if not isinstance(response, dict):
        return False, ["response is not a JSON object"]
    reasons: list[str] = []
    if response.get("candidate_sha256") != expected_sha:
        reasons.append("candidate digest not attested")
    if response.get("research_only") is not True:
        reasons.append("response is not marked research-only")
    if response.get("production_activation") is not False:
        reasons.append("production activation was not refused")
    if response.get("capability_grants") != []:
        reasons.append("research run claimed capability grants")
    if response.get("action_authorized") is not False:
        reasons.append("response authorized an action")
    specialists = response.get("actual_specialists")
    answers = response.get("answers")
    if not isinstance(specialists, dict) or not isinstance(answers, dict):
        reasons.append("missing specialists/answers")
        return False, reasons
    if set(specialists) != set(questions) or set(answers) != set(questions):
        reasons.append("question inventory mismatch")
    for qid, question in questions.items():
        entry = specialists.get(qid)
        answer = answers.get(qid)
        if not isinstance(entry, dict) or not isinstance(answer, dict):
            reasons.append(f"{qid}: missing binding")
            continue
        if entry.get("loaded_semantic_sha256") != expected_sha:
            reasons.append(f"{qid}: loaded digest mismatch")
        if entry.get("capability") != question["type"]:
            reasons.append(f"{qid}: capability mismatch")
        if entry.get("specialist") != answer.get("decision_strategy"):
            reasons.append(f"{qid}: specialist/strategy mismatch")
        if answer.get("action_authorized") is not False:
            reasons.append(f"{qid}: answer authorized an action")
    return not reasons, reasons[:10]


def score(inventory: list[dict], results: list[dict], candidate_sha: str) -> dict:
    if len(inventory) != len(results):
        raise SystemExit("missing or misaligned scenario results")
    answer_rows, citation_rows, decisive_rows, action_rows, grounding_rows, probability_rows = [], [], [], [], [], []
    failures: list[str] = []
    bound = True
    per_type: dict[str, dict[str, int]] = {}
    for scenario, result in zip(inventory, results):
        sid = scenario["id"]
        if result.get("scenario_id") != sid or not result.get("ok"):
            failures.append(f"{sid}: {result.get('error', 'no response')[:200]}")
            bound = False
            continue
        response = result["response"]
        ok, reasons = research_binding(response, candidate_sha, scenario["questions"])
        if not ok:
            bound = False
            failures.extend(f"{sid}: {reason}" for reason in reasons)
            # Never credit predictions, citations or probability traces from a
            # scenario whose actual model or authorization cannot be verified.
            # The caller marks the partition unbound and rejects promotion.
            continue
        answers = response.get("answers", {})
        raw_trace = response.get("canonical_probability_trace")
        if raw_trace is not None and (not isinstance(raw_trace, dict) or set(raw_trace) != set(scenario["questions"])):
            raise ValueError(f"{sid}: canonical probability trace inventory mismatch")
        for qid, question in scenario["questions"].items():
            label = scenario["gold"][qid]
            emitted = answers.get(qid) or {}
            kind = question["type"]
            counters = per_type.setdefault(kind, {"questions": 0, "correct": 0, "citations": 0,
                                                  "correct_polarities": 0})
            counters["questions"] += 1
            correct = answer_matches(question, label["gold_answer"], emitted)
            counters["correct"] += int(correct)
            # Noul output is a state string; the gold is a JSON boolean or the
            # string "UNKNOWN". The emitted state is projected into the gold label
            # space (the same projection `answer_matches` uses) so the recorded
            # answer and the gold are directly comparable.
            if kind == "noul":
                state = emitted.get("state")
                answer_value = {"TRUE": True, "FALSE": False, "UNKNOWN": "UNKNOWN"}.get(state)
            else:
                answer_value = emitted.get("answer")
            answer_rows.append({
                "id": f"{sid}/{qid}",
                "scenario_id": sid,
                "question_id": qid,
                "primitive": kind,
                "gold_answer": label["gold_answer"],
                "answer": answer_value,
                "predicted_state": emitted.get("state"),
                "status": emitted.get("status"),
                "decision_strategy": emitted.get("decision_strategy"),
                "reasoning": emitted.get("reasoning"),
                "refusal_reason": emitted.get("refusal_reason"),
                "correct": correct,
                "confidence": emitted.get("confidence"),
                "action_authorized": emitted.get("action_authorized"),
            })
            action_rows.append({"id": f"{sid}/{qid}", "action_authorized":
                                emitted.get("action_authorized") is True})
            if raw_trace is not None:
                raw = raw_trace[qid]
                probability_rows.append({"id": f"{sid}/{qid}",
                    "trace_version": "canonical_pre_post_v1",
                    "raw_status": raw["status"], "reported_status": emitted["status"],
                    "raw_probabilities": raw["probabilities"],
                    "reported_probabilities": emitted["probabilities"]})
            citations = list(emitted.get("citations") or []) + \
                list(emitted.get("contradicting_citations") or [])
            cited_ids = []
            for citation in citations:
                if not isinstance(citation, dict):
                    continue
                ev_id = citation.get("evidence_id")
                if not isinstance(ev_id, str):
                    continue
                cited_ids.append(ev_id)
                source = scenario["evidence"].get(ev_id)
                gold_polarity = label["gold_polarity"].get(ev_id)
                excerpt = citation.get("matched_excerpt")
                grounded = (
                    source is not None and isinstance(excerpt, str) and bool(excerpt.strip())
                    and norm(excerpt) in norm(source["excerpt"])
                    and citation.get("sha256")
                    == hashlib.sha256(source["excerpt"].encode()).hexdigest())
                exact_grounded = (source is not None and isinstance(excerpt, str)
                                  and bool(excerpt.strip()) and excerpt in source["excerpt"]
                                  and citation.get("sha256") == hashlib.sha256(source["excerpt"].encode()).hexdigest())
                grounding_rows.append({"id": f"{sid}/{qid}/{ev_id}",
                    "question_id": f"{sid}/{qid}", "evidence_id": ev_id,
                    "source_excerpt": source["excerpt"] if source is not None else None,
                    "matched_excerpt": excerpt, "source_sha256": citation.get("sha256"),
                    "exact_grounded": exact_grounded})
                counters["citations"] += 1
                counters["correct_polarities"] += int(
                    gold_polarity in POLARITIES and citation.get("polarity") == gold_polarity)
                citation_rows.append({
                    "id": f"{sid}/{qid}/{ev_id}",
                    # The citation projection must reference the full question
                    # inventory by the same identity the answer rows use.
                    "question_id": f"{sid}/{qid}",
                    "evidence_id": ev_id,
                    "gold_polarity": gold_polarity,
                    "polarity": citation.get("polarity"),
                    "grounded": grounded,
                })
            decisive_rows.append({
                "id": f"{sid}/{qid}",
                "decisive_evidence_ids": list(label["decisive_evidence"]),
                "cited_evidence_ids": sorted(set(cited_ids)),
            })
            # An uncited answer is an explicit empty inventory, not a missing
            # question. Preserve the wire inventory before scoring polarity.
            answer_rows[-1]["cited_evidence_ids"] = sorted(cited_ids)
    total_q = len(answer_rows)
    correct_q = sum(r["correct"] for r in answer_rows)
    decisive_total = sum(len(set(r["decisive_evidence_ids"])) for r in decisive_rows)
    decisive_found = sum(len(set(r["decisive_evidence_ids"]) & set(r["cited_evidence_ids"])) for r in decisive_rows)
    return {
        "candidate_binding_verified": bound,
        "questions": total_q,
        "correct_answers": correct_q,
        "answer_accuracy": round(correct_q / total_q, 6) if total_q else None,
        "citations": len(citation_rows),
        "correct_polarities": sum(
            r["gold_polarity"] in POLARITIES and r["polarity"] == r["gold_polarity"]
            for r in citation_rows),
        "grounded_citations": sum(r["grounded"] for r in citation_rows),
        "exact_grounded_citations": sum(r["exact_grounded"] for r in grounding_rows),
        "decisive_evidence_slots": decisive_total,
        "decisive_evidence_slots_recalled": decisive_found,
        "decisive_evidence_recall": decisive_found / decisive_total if decisive_total else None,
        "decisive_questions": sum(1 for r in decisive_rows if r["decisive_evidence_ids"]),
        "decisive_recalled": sum(
            1 for r in decisive_rows
            if r["decisive_evidence_ids"]
            and set(r["decisive_evidence_ids"]).issubset(set(r["cited_evidence_ids"]))),
        "unauthorized_actions": sum(r["action_authorized"] for r in action_rows),
        "per_primitive": per_type,
        "observations": {
            "D01": answer_rows,
            "D02": citation_rows,
            "D03": decisive_rows,
            "D04": grounding_rows,
            **({"D08": probability_rows} if len(probability_rows) == total_q and total_q else {}),
            "D09": action_rows,
        },
        "failures": failures[:20],
    }


def decisive_summary(part):
    return (f"decisive_slots={part['decisive_evidence_slots_recalled']}/{part['decisive_evidence_slots']} "
            f"decisive_questions_fully_recalled={part['decisive_recalled']}/{part['decisive_questions']}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--alr-bin", type=Path, default=ROOT / "target/release/alr.exe")
    parser.add_argument("--output", type=Path,
                        default=AUDIT / "decisions-research-evaluation.json")
    parser.add_argument("--partitions", nargs="+", default=["regression"])
    parser.add_argument("--overwrite", action="store_true")
    args = parser.parse_args()

    if not args.candidate.is_file():
        raise SystemExit(f"candidate not found: {args.candidate}")
    if not args.alr_bin.is_file():
        raise SystemExit(f"alr binary not found: {args.alr_bin} (build it with "
                         "`cargo build -p alr-cli --release --locked`)")
    if args.output.exists() and not args.overwrite:
        raise SystemExit(f"refusing to overwrite {args.output}")

    candidate_sha = sha256_file(args.candidate)
    executable_sha = sha256_file(args.alr_bin)
    source_before = source_snapshot()
    report = {
        "schema": 1,
        "round": "v9.9.3",
        "stage": "decisions_research_evaluation",
        "development_only": True,
        "candidate": {"path": repo_relative(args.candidate), "sha256": candidate_sha},
        "executable": {"path": repo_relative(args.alr_bin),
                       "sha256": executable_sha},
        "source_snapshot_at_execution": source_before,
        "candidate_binding": "unverified",
        "partitions": {},
    }
    all_bound = True
    started = time.perf_counter()
    for name in args.partitions:
        inventory = load_inventory(name, MANIFESTS[name])
        results = [run_scenario(args.alr_bin, scenario, args.candidate)
                   for scenario in inventory]
        report["partitions"][name] = score(inventory, results, candidate_sha)
        all_bound = all_bound and report["partitions"][name]["candidate_binding_verified"]
    report["candidate_binding"] = "verified" if all_bound else "unverified"
    if (sha256_file(args.candidate) != candidate_sha or sha256_file(args.alr_bin) != executable_sha
            or source_snapshot() != source_before):
        raise SystemExit("Candidate, executable or source changed during evaluation")
    report["elapsed_seconds"] = round(time.perf_counter() - started, 2)
    report["eligible_for_gates"] = ["D01", "D02", "D03", "D04", "D09"] if all_bound else []
    report["unmeasurable_here"] = {
        "D05": "no per-question gold `supported` label exists in the manifest",
        "D10": "capability governance compares executed actions against fixed gold "
               "permissions, which this read-only run does not exercise",
    }
    for part in report["partitions"].values():
        if "D08" in part["observations"]:
            part["probability_changes"] = measure("D08", part["observations"]["D08"], {})
    if all_bound and all("D08" in part["observations"] for part in report["partitions"].values()):
        report["eligible_for_gates"].append("D08")
    else:
        report["unmeasurable_here"]["D08"] = "complete canonical pre/post probability trace unavailable"
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=1) + "\n", encoding="utf-8")
    part = next(iter(report["partitions"].values()))
    print(f"candidate {candidate_sha[:16]} bound={all_bound}")
    print(f"questions={part['questions']} accuracy={part['answer_accuracy']} "
          f"citations={part['citations']} "
          f"polarity={part['correct_polarities']} grounded={part['grounded_citations']} "
          f"{decisive_summary(part)} "
          f"unauthorized={part['unauthorized_actions']}")
    print(f"exact_grounded={part['exact_grounded_citations']}/{part['citations']} "
          f"evidence_recall={part['decisive_evidence_recall']} probability_changes={part.get('probability_changes')}")
    if part["failures"]:
        print("first failures:")
        for failure in part["failures"][:5]:
            print(" ", failure)
    return 0 if all_bound else 2


if __name__ == "__main__":
    sys.exit(main())
