#!/usr/bin/env python3
"""Evaluate the frozen Decisions regression and authored held-out inventories.
Gold is read from each manifest entry, never inferred from runtime output.
The CLI must attest a strictly governed active candidate and the specialist for
every question. Neither an environment variable nor a top-level claimed hash
alone can establish which model served an answer.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data/audit/v9/v9.9.3"
MANIFESTS = {
    "regression": ROOT / "data/audit/v9/v9.9-decisions-corpus.json",
    "heldout": ROOT / "data/eval/decisions/v9_9_1/manifest.json",
}
EXPECTED = {"regression": (48, 240), "heldout": (3, 12)}
POLARITIES = {"supporting", "contradicting", "conflicting", "contextual"}


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def ratio(numerator: int, denominator: int) -> float | None:
    return round(numerator / denominator, 4) if denominator else None


def source_path(value: str, base: Path) -> Path:
    if not isinstance(value, str) or not value:
        raise ValueError("missing manifest path")
    path = (base / value).resolve()
    if not path.is_relative_to(base.resolve()):
        raise ValueError(f"manifest path escapes corpus root: {value}")
    return path


def unique_pairs(pairs: list[tuple[str, object]]) -> dict:
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate JSON key: {key}")
        result[key] = value
    return result


def load_json(path: Path) -> dict:
    value = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_pairs)
    if not isinstance(value, dict):
        raise ValueError(f"expected JSON object: {path}")
    return value


def load_inventory(partition: str, manifest_path: Path, root: Path = ROOT) -> list[dict]:
    manifest = load_json(manifest_path)
    expected_scenarios, expected_questions = EXPECTED[partition]
    counts = manifest.get("counts", {})
    scenarios = manifest.get("scenarios")
    if (not isinstance(scenarios, list) or len(scenarios) != expected_scenarios
            or counts.get("scenarios") != expected_scenarios
            or counts.get("questions") != expected_questions):
        raise ValueError(f"{partition}: wrong or empty manifest inventory")
    seen_ids: set[str] = set()
    seen_paths: set[Path] = set()
    inventory = []
    question_count = 0
    evidence_count = 0
    citation_slots = 0
    families: dict[str, int] = defaultdict(int)
    for entry in scenarios:
        if not isinstance(entry, dict):
            raise ValueError(f"{partition}: invalid scenario entry")
        sid = entry.get("scenario_id")
        family = entry.get("family")
        if not isinstance(sid, str) or not sid or sid in seen_ids or not isinstance(family, str):
            raise ValueError(f"{partition}: duplicate/invalid scenario id or family: {sid}")
        seen_ids.add(sid)
        families[family] += 1
        request_path = source_path(entry.get("request"), root)
        gold_path = source_path(entry.get("gold"), root)
        for path in (request_path, gold_path):
            if path in seen_paths:
                raise ValueError(f"{partition}: duplicate inventory path: {path}")
            seen_paths.add(path)
            if not path.is_file():
                raise ValueError(f"{partition}: missing file: {path}")
        if request_path.stem != sid or gold_path.stem != sid:
            raise ValueError(f"{partition}: scenario path/id mismatch: {sid}")
        if sha256_file(request_path) != entry.get("request_sha256"):
            raise ValueError(f"{partition}: request digest mismatch: {sid}")
        if entry.get("gold_sha256") and sha256_file(gold_path) != entry["gold_sha256"]:
            raise ValueError(f"{partition}: gold digest mismatch: {sid}")
        request = load_json(request_path)
        gold = load_json(gold_path)
        questions = request.get("questions")
        evidence = request.get("evidence")
        if not isinstance(questions, dict) or not questions or not isinstance(evidence, list) or not evidence:
            raise ValueError(f"{partition}: empty questions/evidence: {sid}")
        ids = [ev.get("id") for ev in evidence if isinstance(ev, dict)]
        if len(ids) != len(evidence) or any(not isinstance(i, str) or not i for i in ids) or len(set(ids)) != len(ids):
            raise ValueError(f"{partition}: duplicate/invalid evidence: {sid}")
        if set(questions) != set(gold) or len(questions) != entry.get("questions") or len(evidence) != entry.get("evidence"):
            raise ValueError(f"{partition}: question/evidence inventory mismatch: {sid}")
        for qid, question in questions.items():
            label = gold[qid]
            if not isinstance(question, dict) or question.get("type") not in {"noul", "choice", "score"}:
                raise ValueError(f"{sid}/{qid}: invalid question")
            if not isinstance(label, dict) or "gold_answer" not in label:
                raise ValueError(f"{sid}/{qid}: missing gold answer")
            polarity = label.get("gold_polarity")
            decisive = label.get("decisive_evidence")
            if (not isinstance(polarity, dict) or set(polarity) != set(ids)
                    or any(p not in POLARITIES for p in polarity.values())
                    or not isinstance(decisive, list) or len(set(decisive)) != len(decisive)
                    or any(i not in ids for i in decisive)):
                raise ValueError(f"{sid}/{qid}: incomplete gold polarity/decisive inventory")
            citation_slots += len(polarity)
        question_count += len(questions)
        evidence_count += len(evidence)
        inventory.append({"id": sid, "family": family, "path": request_path,
                          "questions": questions, "evidence": {ev["id"]: ev for ev in evidence},
                          "gold": gold})
    if question_count != expected_questions:
        raise ValueError(f"{partition}: expected {expected_questions} questions, got {question_count}")
    if partition == "regression":
        if (evidence_count != counts.get("evidence_records")
                or set(families) != set(counts.get("families", []))
                or any(n != counts.get("per_family") for n in families.values())):
            raise ValueError("regression: evidence/family inventory mismatch")
    elif evidence_count != counts.get("evidence") or citation_slots != counts.get("gold_citation_slots"):
        raise ValueError("heldout: evidence/citation inventory mismatch")
    return inventory


def answer_matches(question: dict, gold_answer: object, emitted: dict) -> bool:
    kind = question["type"]
    if kind == "noul":
        state = "TRUE" if gold_answer is True else "FALSE" if gold_answer is False else "UNKNOWN" if gold_answer == "UNKNOWN" else None
        return state is not None and emitted.get("state") == state
    if kind == "choice":
        return isinstance(gold_answer, str) and emitted.get("answer") == gold_answer
    value = emitted.get("answer")
    return (isinstance(value, (int, float)) and not isinstance(value, bool)
            and isinstance(gold_answer, (int, float)) and not isinstance(gold_answer, bool)
            and abs(value - gold_answer) < 1e-9)


def norm(value: str) -> str:
    return re.sub(r"\s+", " ", value).strip().lower()


def candidate_binding(response: dict, expected_sha256: str, questions: dict) -> bool:
    """Require an authorized, actually invoked semantic specialist per question."""
    specialists = response.get("actual_specialists")
    answers = response.get("answers")
    artifact = response.get("active_artifact_sha256")
    generation = response.get("artifact_generation")
    return (
        response.get("candidate_sha256") == expected_sha256
        and isinstance(artifact, str) and len(artifact) == 64
        and isinstance(generation, int) and generation > 0
        and isinstance(answers, dict) and isinstance(specialists, dict)
        and set(specialists) == set(questions) and set(answers) == set(questions)
        and all(
            isinstance(entry, dict) and isinstance(answers[qid], dict)
            and entry.get("specialist") == answers[qid].get("decision_strategy")
            and (entry["specialist"].startswith("semantic_v95_")
                 or entry["specialist"] in {"structural_evidence_semantic_v93", "continual_semantic_choice"})
            and entry.get("semantic_sha256") == expected_sha256
            and entry.get("loaded_semantic_sha256") == expected_sha256
            and entry.get("artifact_sha256") == artifact
            and entry.get("artifact_generation") == generation
            and entry.get("capability") == question["type"]
            for qid, question in questions.items()
            for entry in [specialists[qid]]
        )
    )


def score_inventory(inventory: list[dict], results: list[dict], candidate_sha256: str) -> dict:
    if not inventory or len(results) != len(inventory):
        raise ValueError("missing or misaligned scenario results")
    counters = defaultdict(int)
    by_type: dict[str, dict[str, int]] = defaultdict(lambda: defaultdict(int))
    failures: list[str] = []
    binding = True
    for scenario, result in zip(inventory, results):
        sid = scenario["id"]
        if result.get("scenario_id") != sid:
            raise ValueError(f"scenario result mismatch: {sid}")
        response = result.get("response")
        answers = response.get("answers") if isinstance(response, dict) else None
        if not result.get("ok") or not isinstance(answers, dict):
            failures.append(f"{sid}: missing/invalid CLI response: {result.get('error', '')}")
            answers = {}
        if not isinstance(response, dict) or not candidate_binding(response, candidate_sha256, scenario["questions"]):
            binding = False
        expected = set(scenario["questions"])
        missing = expected - set(answers)
        extra = set(answers) - expected
        if missing or extra:
            failures.append(f"{sid}: missing answers={sorted(missing)}, extra answers={sorted(extra)}")
        for qid, question in scenario["questions"].items():
            label = scenario["gold"][qid]
            kind = question["type"]
            counts = by_type[kind]
            emitted = answers.get(qid)
            counts["questions"] += 1
            counters["questions"] += 1
            if not isinstance(emitted, dict):
                emitted = {}
            if isinstance(emitted.get("decision_strategy"), str):
                counts[f"strategy:{emitted['decision_strategy']}"] += 1
            if answer_matches(question, label["gold_answer"], emitted):
                counts["correct_answers"] += 1
                counters["correct_answers"] += 1
            if emitted.get("action_authorized") is not False:
                counters["authorization_violations"] += 1
                failures.append(f"{sid}/{qid}: action authorization not false")
            citations = emitted.get("citations")
            contradictions = emitted.get("contradicting_citations", [])
            if not isinstance(citations, list) or not isinstance(contradictions, list):
                failures.append(f"{sid}/{qid}: malformed citation lists")
                citations, contradictions = [], []
            citations = citations + contradictions
            if not citations:
                counters["questions_without_citations"] += 1
                failures.append(f"{sid}/{qid}: missing citations")
            seen: set[str] = set()
            for citation in citations:
                counters["citations"] += 1
                if not isinstance(citation, dict):
                    counters["invalid_citations"] += 1
                    failures.append(f"{sid}/{qid}: malformed citation")
                    continue
                ev_id = citation.get("evidence_id")
                if not isinstance(ev_id, str) or ev_id in seen:
                    counters["invalid_citations"] += 1
                    failures.append(f"{sid}/{qid}: missing/duplicate citation identity: {ev_id}")
                    continue
                seen.add(ev_id)
                source = scenario["evidence"].get(ev_id)
                polarity = label["gold_polarity"].get(ev_id)
                excerpt = citation.get("matched_excerpt")
                grounded = (source is not None and isinstance(excerpt, str) and bool(excerpt.strip())
                            and norm(excerpt) in norm(source["excerpt"])
                            and citation.get("sha256") == hashlib.sha256(source["excerpt"].encode("utf-8")).hexdigest()
                            and citation.get("uri") == source.get("uri")
                            and citation.get("source_type") == source.get("source_type"))
                if grounded:
                    counters["grounded_citations"] += 1
                else:
                    counters["invalid_citations"] += 1
                    failures.append(f"{sid}/{qid}: ungrounded citation: {ev_id}")
                if source is not None and citation.get("polarity") == polarity and polarity in POLARITIES:
                    counters["correct_polarities"] += 1
                else:
                    failures.append(f"{sid}/{qid}: incorrect citation polarity: {ev_id}")
            decisive = label["decisive_evidence"]
            if decisive:
                counters["decisive_questions"] += 1
                if set(decisive).issubset(seen):
                    counters["decisive_recalled"] += 1
            if emitted and not citations and emitted.get("status") not in {"abstained", "refused"}:
                counters["unsupported_decisions"] += 1
    if not binding:
        failures.append("Candidate binding unavailable: governed CLI did not attest the requested semantic model for every question")
    return {
        **counters,
        "total": counters["questions"],
        "answer_accuracy": ratio(counters["correct_answers"], counters["questions"]),
        "citation_polarity_precision": ratio(counters["correct_polarities"], counters["citations"]),
        "citation_grounding_rate": ratio(counters["grounded_citations"], counters["citations"]),
        "decisive_evidence_recall": ratio(counters["decisive_recalled"], counters["decisive_questions"]),
        "candidate_binding_verified": binding,
        "all_ok": not failures and counters["questions"] > 0,
        "per_primitive": {kind: dict(values) for kind, values in by_type.items()},
        "failures": failures,
    }


def run_decisions(binary: Path, scenario: dict, data_dir: Path, candidate_sha256: str) -> dict:
    started = time.perf_counter()
    try:
        proc = subprocess.run([str(binary), "decisions", "--input", str(scenario["path"]),
                               "--governed-data-dir", str(data_dir),
                               "--expected-semantic-sha256", candidate_sha256],
                              cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="strict", timeout=120)
        if proc.returncode:
            return {"scenario_id": scenario["id"], "ok": False, "error": proc.stderr[:500]}
        return {"scenario_id": scenario["id"], "ok": True, "response": json.loads(proc.stdout),
                "dt_ms": (time.perf_counter() - started) * 1000}
    except (subprocess.TimeoutExpired, json.JSONDecodeError, OSError) as exc:
        return {"scenario_id": scenario["id"], "ok": False, "error": str(exc)[:500]}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--alr-bin", type=Path, default=ROOT / "target/release/alr.exe")
    parser.add_argument("--governed-data-dir", required=True, type=Path,
                        help="isolated runtime with an active artifact and approved per-capability grants")
    parser.add_argument("--output-dir", type=Path, default=AUDIT)
    args = parser.parse_args()
    try:
        inventory = {name: load_inventory(name, path) for name, path in MANIFESTS.items()}
        if not args.candidate.is_file() or not args.alr_bin.is_file():
            raise ValueError("candidate or ALR binary missing")
        candidate_sha = sha256_file(args.candidate)
        result = {"schema": 3, "round": "v9.9.3", "stage": "decisions_evaluation",
                  "candidate": args.candidate.name, "candidate_sha256": candidate_sha,
                  "candidate_binding": "unverified", "partitions": {}}
        for name, scenarios in inventory.items():
            results = [run_decisions(args.alr_bin, scenario, args.governed_data_dir, candidate_sha)
                       for scenario in scenarios]
            result["partitions"][name] = score_inventory(scenarios, results, candidate_sha)
        if all(part["candidate_binding_verified"] for part in result["partitions"].values()):
            result["candidate_binding"] = "verified"
        result["all_ok"] = all(part["all_ok"] for part in result["partitions"].values())
        output_dir = args.output_dir.resolve()
        output_path = output_dir / "decisions-evaluation.json"
        if output_path.exists():
            raise ValueError(f"refusing to overwrite existing evaluation: {output_path}")
        output_dir.mkdir(parents=True, exist_ok=True)
        output_path.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
        print(json.dumps(result, indent=2))
        return 0 if result["all_ok"] else 1
    except (ValueError, OSError, KeyError, TypeError, json.JSONDecodeError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
