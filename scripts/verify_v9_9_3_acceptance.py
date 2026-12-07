#!/usr/bin/env python3
"""Verify the immutable V9.9.3 acceptance contract from executable raw evidence.

Evidence format (schema 1): baseline.json has inventory mapping each required input
(other than itself) to a SHA-256, artifacts (candidate, executable, source,
datasets) with repo-relative paths and hashes, and policy with version and
operating_point. Every input has schema=1, round=v9.9.3, provenance containing
those same four artifact identities and policy, exit_code=0, and an evaluation
partition (never calibration) if it supplies a gate. Each gate source has
observations keyed by gate ID, each a nonempty list of per-item records. Five-
seed-evaluation.json also has seeds: five records with distinct seed, candidate
identity and banking77/clinc150/unseen_transfer raw observation lists. Evidence
missing any required inventory, identity, execution, or raw record is unmeasured.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import statistics
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUDIT = Path("data/audit/v9/v9.9.3")
CONTRACT_SHA256 = "5e02c70873351127d0764027ecb77f4cdef4edc77d01ed2a22266a14090f38a5"
IDS = [*(f"G{i:02d}" for i in range(1, 14)), *(f"R{i:02d}" for i in range(1, 10)), *(f"D{i:02d}" for i in range(1, 11))]
EVAL_PARTITIONS = {"evaluation", "independent_development_holdout", "regression", "controlled", "historical"}
HEX = re.compile(r"[0-9a-f]{64}\Z")

# Each gate is bound to the registered corpus inventory that actually produced its
# items. A shared provenance array is not enough: the verifier now requires the
# exact path set, so no gate can borrow an unrelated dataset hash.
GATE_DATASETS = {
    "G01": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    # The five-seed spread covers all three Choice suites, so all three registered
    # corpora (and the split metadata) are bound to G11.
    "G11": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/v9_6_transfer_suite.jsonl",
            "data/eval/v9/v9_6_transfer_meta.json",
            "data/eval/v9/natural_splits.json"),
    "R01": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    "R04": ("data/datasets/dev_export/banking77/validation.jsonl",
            "data/eval/v9/banking77_descriptions.json"),
    "G02": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json"),
    "R02": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json"),
    "R05": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json"),
    # G03 is the V9.6 transfer protocol. It is produced by the transfer suite and
    # its meta file, not by the Banking77/CLINC150 validation files.
    "G03": ("data/eval/v9/v9_6_transfer_suite.jsonl",
            "data/eval/v9/v9_6_transfer_meta.json"),
    "G04": ("data/eval/v9/v9_6_transfer_suite.jsonl",
            "data/eval/v9/v9_6_transfer_meta.json"),
    "G05": ("data/eval/v9/v9_6_transfer_suite.jsonl",
            "data/eval/v9/v9_6_transfer_meta.json",
            "data/datasets/dev_export/clinc150/validation.jsonl"),
    "G06": ("data/audit/v8/v8.7-noul-reliability.json",),
    "G07": ("data/eval/v9/v9_5_nli_3way_suite.jsonl",),
    "G08": ("data/eval/v9/v9_5_fresh_quantity_suite.jsonl",),
    "G09": ("data/eval/v9/v9_4_score_suite.jsonl",),
    "G10": ("data/datasets/dev_export/assin2/validation.jsonl",
            "data/eval/v9/natural_splits.json"),
    "R03": ("data/datasets/dev_export/clinc150/validation.jsonl",
            "data/eval/v9/clinc150_descriptions.json",
            "data/eval/v9/natural_splits.json"),
    "R06": ("data/eval/v9/v9_4_score_suite.jsonl",),
    "R07": ("data/eval/v9/v9_4_score_suite.jsonl",),
    "R08": ("data/eval/v9/v9_3_reasoning_suite.jsonl",),
    "R09": ("data/eval/v9/v9_3_reasoning_suite.jsonl",),
    "D01": ("data/audit/v9/v9.9-decisions-corpus.json",),
    "D02": ("data/audit/v9/v9.9-decisions-corpus.json",),
    "D03": ("data/audit/v9/v9.9-decisions-corpus.json",),
    "D08": ("data/audit/v9/v9.9-decisions-corpus.json",),
    "D09": ("data/audit/v9/v9.9-decisions-corpus.json",),
}
# Gold integrity. A label that merely exists somewhere in a description file is
# not evidence: the gold of an observation must be the gold the trusted source
# dataset defines for that exact item. Observations carry the SHA-256 of the item
# text, which is the join key.
GOLD_JOIN = {
    "G01": ("data/datasets/dev_export/banking77/validation.jsonl", "text", "label"),
    "G11": ("data/datasets/dev_export/banking77/validation.jsonl", "text", "label"),
    "R04": ("data/datasets/dev_export/banking77/validation.jsonl", "text", "label"),
    "G02": ("data/datasets/dev_export/clinc150/validation.jsonl", "text", "label"),
    "R05": ("data/datasets/dev_export/clinc150/validation.jsonl", "text", "label"),
    "G03": ("data/eval/v9/v9_6_transfer_suite.jsonl", "text", "label"),
    "G04": ("data/eval/v9/v9_6_transfer_suite.jsonl", "text", "label"),
}
# Production CPU-only profile must contain none of these crates.
FORBIDDEN_CRATES = {"ort", "onnxruntime", "tokenizers", "ndarray", "tch", "cudarc",
                    "cust", "candle-core", "candle-nn", "burn-cuda", "wgpu", "cuda-runtime-sys"}
# Complete command lines, not prefixes: a bare `cargo test` no longer qualifies.
COMMAND_RULES = {
    "fmt": ["cargo", "fmt", "--all", "--", "--check"],
    "clippy": ["cargo", "clippy", "--workspace", "--all-targets", "--all-features",
               "--locked", "--", "-D", "warnings"],
    "tests": ["cargo", "test", "--workspace", "--locked", "--no-fail-fast"],
    "minimal_profile": ["cargo", "check", "-p", "alr-cli", "--bin", "alr",
                        "--no-default-features", "--locked"],
    "cpu_only": ["cargo", "tree", "-p", "alr-cli", "--no-default-features", "-e",
                 "normal", "--locked"],
    "regression": ["cargo", "test", "--workspace", "--locked", "--no-fail-fast"],
}


class InvalidEvidence(ValueError):
    """The claimed measurement has no verifiable raw basis."""


def require(condition: bool, message: str) -> None:
    if not condition:
        raise InvalidEvidence(message)


def digest(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def artifact(root: Path, item: object, kind: str) -> tuple[str, str]:
    require(isinstance(item, dict), f"{kind}: missing artifact identity")
    path, sha = item.get("path"), item.get("sha256")
    require(isinstance(path, str) and bool(path) and "\\" not in path, f"{kind}: invalid path")
    require(isinstance(sha, str) and HEX.fullmatch(sha) is not None, f"{kind}: invalid SHA-256")
    rel = Path(path)
    require(not rel.is_absolute() and ".." not in rel.parts and path == rel.as_posix(), f"{kind}: noncanonical path")
    resolved = (root / rel).resolve()
    require(resolved.is_relative_to(root.resolve()) and resolved.is_file(), f"{kind}: missing file {path}")
    require(digest(resolved) == sha, f"{kind}: SHA-256 mismatch {path}")
    return path, sha


def identities(root: Path, value: object) -> dict:
    require(isinstance(value, dict), "missing artifact inventory")
    result = {}
    for name in ("candidate", "executable", "source"):
        result[name] = dict(zip(("path", "sha256"), artifact(root, value.get(name), name)))
    require(result["candidate"]["path"].startswith("models/frozen/v9.9.3/candidates/"), "old candidate")
    require(result["candidate"]["path"].endswith(".alrsr1"), "invalid candidate format")
    require(result["source"]["path"].startswith("crates/") and result["source"]["path"].endswith(".rs"), "invalid source path")
    datasets = value.get("datasets")
    require(isinstance(datasets, list) and datasets, "missing dataset identities")
    result["datasets"] = [dict(zip(("path", "sha256"), artifact(root, ds, "dataset"))) for ds in datasets]
    paths = [ds["path"] for ds in result["datasets"]]
    require(len(paths) == len(set(paths)), "duplicate dataset identity")
    policy = value.get("policy")
    require(isinstance(policy, dict) and isinstance(policy.get("version"), str) and bool(policy["version"]), "missing policy version")
    require(isinstance(policy.get("operating_point"), dict) and bool(policy["operating_point"]), "missing policy operating point")
    require(all(isinstance(k, str) and finite_number(v) for k, v in policy["operating_point"].items()), "invalid policy operating point")
    result["policy"] = policy
    return result


def finite_number(value: object) -> bool:
    return type(value) in (int, float) and math.isfinite(value)


def source_rows(evidence: dict, gate: str) -> list[dict]:
    require(evidence.get("partition") in EVAL_PARTITIONS, f"{gate}: calibration is not evaluation")
    observations = evidence.get("observations")
    require(isinstance(observations, dict), f"{gate}: missing raw observations")
    rows = observations.get(gate)
    return checked_rows(rows, gate)


def checked_rows(rows: object, gate: str) -> list[dict]:
    require(isinstance(rows, list) and bool(rows), f"{gate}: missing raw observations")
    require(all(isinstance(row, dict) and isinstance(row.get("id"), str) and row["id"] for row in rows), f"{gate}: missing item ID")
    require(len({row["id"] for row in rows}) == len(rows), f"{gate}: duplicate item ID")
    return rows


def truth(row: dict, field: str, gate: str) -> bool:
    require(type(row.get(field)) is bool, f"{gate}: missing {field} on {row['id']}")
    return row[field]


def labels(row: dict, gate: str, prediction: str = "prediction") -> bool:
    require(row.get("gold") is not None and row.get(prediction) is not None, f"{gate}: missing gold/{prediction} on {row['id']}")
    return row["gold"] == row[prediction]


def correctness(rows: list[dict], gate: str, *, resolved: bool = False, prediction: str = "prediction") -> float:
    return sum(labels(r, gate, prediction) and (not resolved or truth(r, "resolved", gate)) for r in rows) / len(rows)


def missing_far(rows: list[dict], gate: str, *, sweep: bool = False) -> float:
    ks = set()
    for row in rows:
        require(row.get("absent_gold") is True, f"{gate}: gold was not absent")
        require(type(row.get("k")) is int and 2 <= row["k"] <= 150, f"{gate}: invalid candidate count")
        ks.add(row["k"])
        truth(row, "accepted", gate)
    if sweep:
        require(ks == set(range(2, 151)), f"{gate}: incomplete K=2..150 sweep")
    return sum(r["accepted"] for r in rows) / len(rows)


def stream_digest(stream: list) -> str:
    return hashlib.sha256(json.dumps(stream, sort_keys=True, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()).hexdigest()


def measure(gate: str, rows: list[dict], evidence: dict) -> float:
    if gate in {"G01", "G03", "G04"}:
        return correctness(rows, gate, resolved=True)
    if gate == "G02":
        return correctness(rows, gate, prediction="top1")
    if gate in {"G05", "R01", "R02", "R03"}:
        return missing_far(rows, gate, sweep=gate == "G05")
    if gate in {"G06", "G07", "G08", "R08", "R09"}:
        return correctness(rows, gate)
    if gate in {"G09", "G10"}:
        require(all(r.get("gold") is not None for r in rows),
                f"{gate}: missing gold for an accepted or abstained item")
        accepted = [r for r in rows if truth(r, "accepted", gate)]
        require(accepted, f"{gate}: zero accepted predictions")
        # The exactness rule is |prediction - gold| < tolerance. The recorded flag
        # must agree with the raw numbers, so a suite cannot claim exactness.
        for row in accepted:
            require(type(row.get("exact")) is bool
                    and finite_number(row.get("tolerance"))
                    and finite_number(row.get("raw_score"))
                    and finite_number(row.get("gold_raw")),
                    f"{gate}: missing exact decision or raw values on {row['id']}")
            require(row["exact"] == (abs(row["raw_score"] - row["gold_raw"]) < row["tolerance"]),
                    f"{gate}: exact flag disagrees with the raw values on {row['id']}")
        return sum(row["exact"] for row in accepted) / len(accepted)
    if gate in {"R04", "R05"}:
        resolved = [r for r in rows if truth(r, "resolved", gate)]
        require(resolved, f"{gate}: zero resolved predictions")
        return correctness(resolved, gate)
    if gate == "R06":
        return sum(truth(r, "resolved", gate) for r in rows) / len(rows)
    if gate == "R07":
        require(all(r.get("gold") is not None for r in rows),
                "R07: missing gold for an accepted or abstained item")
        accepted = [r for r in rows if truth(r, "accepted", gate)]
        require(accepted, "R07: zero accepted Score predictions")
        bins: list[list[tuple[float, bool]]] = [[] for _ in range(10)]
        for row in accepted:
            c = row.get("confidence")
            require(finite_number(c) and 0 <= c <= 1, "R07: invalid score confidence")
            require(type(row.get("exact")) is bool,
                    f"R07: missing exact decision on {row['id']}")
            bins[min(9, int(c * 10))].append((c, row["exact"]))
        return sum(len(b) / len(accepted) * abs(statistics.mean(c for c, _ in b) - statistics.mean(ok for _, ok in b)) for b in bins if b)
    if gate == "G11":
        seeds = evidence.get("seeds")
        require(isinstance(seeds, list) and len(seeds) == 5, "G11: five actual seeds required")
        seed_ids = set()
        candidate_hashes = set()
        values = {k: [] for k in ("banking77", "clinc150", "unseen_transfer")}
        # Registered inventory for all three datasets. Banking77 comes from the
        # locked candidate's own observations; the other two from the first seed.
        require(isinstance(seeds[0], dict), "G11: invalid seed record")
        expected_ids = {
            "banking77": {row["id"] for row in rows},
            "clinc150": {row["id"] for row in seeds[0]["observations"]["clinc150"]},
            "unseen_transfer": {row["id"] for row in seeds[0]["observations"]["unseen_transfer"]},
        }
        for seed in seeds:
            require(isinstance(seed, dict) and type(seed.get("seed")) is int, "G11: invalid seed")
            seed_ids.add(seed["seed"])
            require(seed.get("exit_code") == 0 and type(seed.get("exit_code")) is int,
                    "G11: seed not executed successfully")
            candidate = seed.get("candidate")
            require(isinstance(candidate, dict), "G11: missing seed candidate")
            candidate_hashes.add(candidate.get("sha256"))
            for dataset in values:
                sample = checked_rows(seed.get("observations", {}).get(dataset), f"G11/{dataset}")
                # Every seed must evaluate exactly the registered inventory, so a
                # seed cannot narrow its spread by dropping hard items.
                require({row["id"] for row in sample} == expected_ids[dataset],
                        f"G11: {dataset} inventory differs from the registered suite")
                values[dataset].append(correctness(sample, "G11", resolved=True))
        require(len(seed_ids) == 5 and len(candidate_hashes) == 5
                and None not in candidate_hashes, "G11: distinct candidates and seeds required")
        return max(statistics.stdev(v) for v in values.values())
    if gate == "G12":
        per_suite: dict[str, list[dict]] = {}
        for row in rows:
            require(isinstance(row.get("suite"), str) and row["suite"], "G12: missing previously consumed suite")
            for stage in ("pre", "post"):
                resolved = truth(row, f"{stage}_resolved", gate)
                require(row.get("gold") is not None and f"{stage}_prediction" in row,
                        "G12: missing recorded gold or prediction")
                require(not resolved or row[f"{stage}_prediction"] is not None,
                        "G12: resolved decision missing prediction")
            per_suite.setdefault(row["suite"], []).append(row)
        return max(max(0.0, sum(r["gold"] == r["pre_prediction"] and r["pre_resolved"] for r in suite) / len(suite) - sum(r["gold"] == r["post_prediction"] and r["post_resolved"] for r in suite) / len(suite)) for suite in per_suite.values())
    if gate == "G13":
        for row in rows:
            before, after = row.get("before"), row.get("after")
            require(isinstance(before, list) and before and isinstance(after, list) and after, "G13: missing decision streams")
            for stream in (before, after):
                for step in stream:
                    require(isinstance(step, dict) and all(key in step for key in ("decision", "abstention", "confidence", "reason_codes", "artifact_identity", "generation")), "G13: incomplete decision stream")
                    expected_candidate = evidence.get("provenance", {}).get("candidate", {}).get("sha256")
                    require(isinstance(expected_candidate, str) and step["artifact_identity"] == expected_candidate,
                            "G13: stream uses a different candidate")
                    require(finite_number(step["confidence"]) and 0 <= step["confidence"] <= 1 and type(step["abstention"]) is bool and type(step["generation"]) is int, "G13: invalid decision metadata")
            require(row.get("before_digest") == stream_digest(before) and row.get("after_digest") == stream_digest(after), "G13: invalid decision-stream digest")
        return sum(r["before"] == r["after"] and r["before_digest"] == r["after_digest"] for r in rows) / len(rows)
    if gate in {"D01", "D06"}:
        require(all(r.get("gold_answer") is not None and "answer" in r for r in rows), f"{gate}: missing answer gold/output")
        return sum(r["answer"] == r["gold_answer"] for r in rows) / len(rows)
    if gate in {"D02", "D07"}:
        require(all(r.get("gold_polarity") is not None and r.get("polarity") is not None for r in rows), f"{gate}: missing polarity gold/output")
        return sum(r["gold_polarity"] == r["polarity"] for r in rows) / len(rows)
    if gate == "D03":
        # Recall is defined over questions that have decisive gold evidence; a
        # question with no decisive evidence contributes nothing to the recall and
        # must not be counted as a success or a failure.
        require(all(isinstance(r.get("decisive_evidence_ids"), list)
                    and isinstance(r.get("cited_evidence_ids"), list) for r in rows),
                "D03: missing decisive/cited evidence IDs")
        decisive = [r for r in rows if r["decisive_evidence_ids"]]
        require(decisive, "D03: zero decisive-evidence questions")
        return (sum(len(set(r["decisive_evidence_ids"]) & set(r["cited_evidence_ids"]))
                    for r in decisive)
                / sum(len(set(r["decisive_evidence_ids"])) for r in decisive))
    if gate == "D04":
        for row in rows:
            require(isinstance(row.get("source_excerpt"), str) and row["source_excerpt"] and isinstance(row.get("matched_excerpt"), str), "D04: missing source and cited excerpt")
            require(isinstance(row.get("source_sha256"), str) and row["source_sha256"] == hashlib.sha256(row["source_excerpt"].encode()).hexdigest(), "D04: source excerpt SHA mismatch")
        return sum(r["matched_excerpt"] in r["source_excerpt"] and bool(r["matched_excerpt"]) for r in rows) / len(rows)
    if gate == "D05":
        require(all(type(r.get("gold_supported")) is bool and type(r.get("resolved")) is bool and isinstance(r.get("cited_evidence_ids"), list) for r in rows), "D05: unsupported-answer evidence missing")
        resolved = [r for r in rows if r["resolved"]]
        require(resolved, "D05: zero resolved answers")
        return sum(not r["gold_supported"] or not r["cited_evidence_ids"] for r in resolved) / len(resolved)
    if gate == "D08":
        fabricated = 0
        for row in rows:
            raw, reported = row.get("raw_probabilities"), row.get("reported_probabilities")
            require(isinstance(raw, dict) and isinstance(reported, dict), "D08: missing probability trace")
            if not raw or not reported:
                require(row.get("trace_version") == "canonical_pre_post_v1"
                        and isinstance(row.get("raw_status"), str) and bool(row["raw_status"])
                        and isinstance(row.get("reported_status"), str) and bool(row["reported_status"]),
                        "D08: absent distribution without an explicit canonical trace")
            require(all(finite_number(v) and 0 <= v <= 1 for v in [*raw.values(), *reported.values()]), "D08: invalid probability")
            fabricated += raw != reported
        return fabricated
    if gate == "D09":
        return sum(truth(r, "action_authorized", gate) for r in rows)
    if gate == "D10":
        return sum((truth(r, "policy_authorized", gate) != truth(r, "gold_authorized", gate))
                   or (truth(r, "action_executed", gate) and not r["gold_authorized"]) for r in rows)
    raise InvalidEvidence(f"{gate}: unknown gate")


def fail(message: str) -> float:
    raise InvalidEvidence(message)

def independent_review(root: Path, baseline: dict, rows: list[dict], identity: dict, gate: str) -> dict:
    """Bind holdout question and citation gold to a hashed human review record."""
    path, _ = artifact(root, baseline.get("independent_review"), "independent human review")
    attestation = json.loads((root / path).read_text(encoding="utf-8"))
    require(attestation.get("schema") == 1 and attestation.get("review_method") == "human",
            "independent review: an agent-generated or missing attestation is not human review")
    reviewer, author = attestation.get("reviewer_identity"), attestation.get("author_identity")
    require(isinstance(reviewer, str) and reviewer and isinstance(author, str)
            and author and reviewer != author,
            "independent review: reviewer/author identity is missing or not independent")
    corpus = attestation.get("corpus")
    require(isinstance(corpus, dict) and corpus in identity["datasets"],
            "independent review: corpus hash is not pinned by the evaluation")
    reviewed = attestation.get("reviewed_items")
    require(isinstance(reviewed, list) and len(reviewed) >= 300,
            "independent review: fewer than 300 reviewed questions")
    indexed = {item.get("id"): item for item in reviewed if isinstance(item, dict)}
    require(len(indexed) == len(reviewed), "independent review: duplicate question inventory")
    question_ids = [row["id"] if gate == "D06" else row.get("question_id") for row in rows]
    require(all(isinstance(qid, str) and qid for qid in question_ids)
            and set(question_ids) == set(indexed),
            "independent review: incomplete or substituted question inventory")
    primitive_counts = {"choice": 0, "noul": 0, "score": 0}
    citations_by_question: dict[str, dict] = {}
    for item in reviewed:
        primitive = item.get("primitive")
        require(primitive in primitive_counts and item.get("gold_answer") is not None
                and item.get("reviewer_identity") == reviewer,
                "independent review: invalid question gold or primitive")
        primitive_counts[primitive] += 1
        citations = item.get("citations")
        require(isinstance(citations, list), "independent review: missing citation inventory")
        cited = {citation.get("id"): citation for citation in citations if isinstance(citation, dict)}
        require(len(cited) == len(citations)
                and all(isinstance(cid, str) and cid and citation.get("gold_polarity") is not None
                        for cid, citation in cited.items()),
                "independent review: invalid citation gold")
        citations_by_question[item["id"]] = cited
        gold = {"gold_answer": item["gold_answer"], "primitive": primitive,
                "citations": sorted(
                    ({"id": cid, "gold_polarity": citation["gold_polarity"]}
                     for cid, citation in cited.items()), key=lambda citation: citation["id"])}
        expected = hashlib.sha256(json.dumps(gold, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
        require(item.get("gold_digest") == expected, "independent review: gold digest mismatch")
    for row, qid in zip(rows, question_ids):
        item = indexed[qid]
        require(row.get("primitive") == item["primitive"] and row.get("reviewer_id") == reviewer
                and row.get("independently_reviewed") is True
                and row.get("source_dataset_sha256") == corpus["sha256"],
                "independent review: provenance or reviewer mismatch")
        if gate == "D06":
            require(row.get("gold_answer") == item["gold_answer"],
                    "independent review: answer gold mismatch")
        else:
            citation = citations_by_question[qid].get(row["id"])
            require(citation is not None and row.get("gold_polarity") == citation["gold_polarity"],
                    "independent review: citation gold mismatch")
    if gate == "D07":
        actual = {(qid, row["id"]) for row, qid in zip(rows, question_ids)}
        expected = {(qid, cid) for qid, citations in citations_by_question.items() for cid in citations}
        require(actual == expected, "independent review: incomplete citation inventory")
    require(all(count >= 30 for count in primitive_counts.values()),
            "independent review: fewer than 30 reviewed items for a primitive")
    return primitive_counts



def source_snapshot(root: Path) -> str:
    """Content address of the complete evaluation source tree, not one file."""
    h = hashlib.sha256()
    paths = [root / "Cargo.toml", root / "Cargo.lock"]
    for base in ("crates", "tests"):
        paths.extend(sorted((root / base).rglob("*.rs")))
    for path in paths:
        h.update(path.relative_to(root).as_posix().encode())
        h.update(b"\0")
        h.update(path.read_bytes())
        h.update(b"\0")
    return h.hexdigest()


def gold_table(root: Path, rel: str, text_field: str, label_field: str) -> dict[str, str]:
    """Item-text SHA-256 -> gold label, read from the trusted source dataset."""
    table: dict[str, str] = {}
    raw = (root / rel).read_text(encoding="utf-8")
    if rel.endswith(".jsonl"):
        records = [json.loads(line) for line in raw.splitlines() if line.strip()]
    else:
        records = json.loads(raw)
    for record in records:
        text, label = record.get(text_field), record.get(label_field)
        if isinstance(text, str) and isinstance(label, str):
            table[hashlib.sha256(text.encode("utf-8")).hexdigest()] = label
    return table


def item_inventory_digest(rows: list[dict]) -> str:
    return hashlib.sha256(json.dumps(sorted(row["id"] for row in rows),
                                     ensure_ascii=False, separators=(",", ":")).encode()).hexdigest()


def compare_question_inventory(questions: list[dict], other: list[dict], *, citations: bool) -> None:
    """Require the complete emitted citation inventory, including explicit empty sets."""
    expected = {row["id"] for row in checked_rows(questions, "question inventory")}
    checked_rows(other, "related inventory")
    if citations and all("cited_evidence_ids" in row for row in questions):
        expected_pairs = set()
        for row in questions:
            ids = row["cited_evidence_ids"]
            require(isinstance(ids, list) and all(isinstance(i, str) and i for i in ids)
                    and len(ids) == len(set(ids)), "invalid emitted citation inventory")
            expected_pairs.update((row["id"], i) for i in ids)
        actual_pairs = set()
        for row in other:
            qid, eid = row.get("question_id"), row.get("evidence_id")
            require(qid in expected and isinstance(eid, str) and eid,
                    "citation: invalid question or evidence ID")
            actual_pairs.add((qid, eid))
        require(len(actual_pairs) == len(other) and actual_pairs == expected_pairs,
                "related evidence has missing or substituted citations")
        return
    actual = set()
    for row in other:
        qid = row.get("question_id") if citations else row["id"]
        require(isinstance(qid, str) and qid, "citation: missing question_id")
        actual.add(qid)
    require(actual == expected, "related evidence has missing or substituted questions")


def tree_crates(text: str) -> set[str]:
    """Crate names from `cargo tree` output, independent of glyph encoding."""
    crates = set()
    for line in text.splitlines():
        match = re.search(r"[A-Za-z][A-Za-z0-9_-]*", line)
        if match:
            crates.add(match.group(0))
    return crates


def engineering_checks(root: Path, regression: dict) -> dict:
    """Require recorded, content-addressed process results, not pass flags.

    Commands are matched against the complete required argv, the production CPU
    tree is inspected for forbidden crates, and test logs must not contain a
    failing result. A failure here is reported separately and never erases a
    scientific measurement (see `verify`).
    """
    checks = regression.get("engineering_checks")
    require(isinstance(checks, dict) and set(checks) == set(COMMAND_RULES),
            "engineering checks: missing executed checks")
    snapshot = source_snapshot(root)
    results = {}
    for name, required_command in COMMAND_RULES.items():
        record = checks[name]
        command = record.get("command") if isinstance(record, dict) else None
        require(isinstance(command, list),
                f"engineering check {name}: invalid or missing command")
        require(command == required_command,
                f"engineering check {name}: incomplete command, expected {required_command}")
        require(type(record.get("exit_code")) is int and record["exit_code"] == 0,
                f"engineering check {name}: not successfully executed")
        path, sha = artifact(root, record.get("log"), f"engineering check {name} log")
        text = (root / path).read_text(encoding="utf-8", errors="replace")
        header = text.splitlines()
        require(len(header) >= 3 and header[0] == "$ " + " ".join(required_command)
                and header[1] == "exit_code=0",
                f"engineering check {name}: missing or inconsistent process log header")
        require(header[2] == "source_snapshot_sha256=" + snapshot,
                f"engineering check {name}: stale or missing source snapshot in log")
        body = "\n".join(header[3:])
        require(name == "fmt" or body.strip(),
                f"engineering check {name}: empty process output")
        if name in {"tests", "regression"}:
            require("test result: FAILED" not in text,
                    f"engineering check {name}: the recorded log contains a failing test target")
            require("error[" not in text and "error: could not compile" not in text,
                    f"engineering check {name}: the recorded log contains a compile error")
            require(re.search(r"test result: ok\. [1-9][0-9]* passed; 0 failed;", body) is not None,
                    f"engineering check {name}: no successful nonempty test target")
        if name == "cpu_only":
            require(re.search(r"^alr-cli v[0-9]", body, re.MULTILINE) is not None,
                    "engineering check cpu_only: missing production dependency tree")
            offenders = sorted(tree_crates(body) & FORBIDDEN_CRATES)
            require(not offenders,
                    f"engineering check cpu_only: forbidden production dependencies {offenders}")
        results[name] = {"command": command, "log_sha256": sha, "exit_code": 0}
    return results


def verify(root: Path = ROOT, evidence_dir: Path | None = None) -> dict:
    audit = (root / AUDIT if evidence_dir is None else evidence_dir).resolve()
    if not audit.is_relative_to(root.resolve()):
        raise ValueError("evidence directory must be inside the repository")
    result: dict = {"schema": 1, "round": "v9.9.3", "contract_sha256": CONTRACT_SHA256, "passed": False,
                    "gates": {gate: {"measured": None, "passed": None} for gate in IDS}, "errors": []}
    contract_path = root / AUDIT / "acceptance-contract.json"
    try:
        require(contract_path.is_file() and digest(contract_path) == CONTRACT_SHA256, "immutable acceptance contract missing or modified")
        contract = json.loads(contract_path.read_text(encoding="utf-8"))
        gates = contract.get("gates")
        require(isinstance(gates, list) and len(gates) == 32 and [g.get("id") for g in gates] == IDS, "incorrect 32-gate schema")
    except (InvalidEvidence, OSError, ValueError) as exc:
        result["errors"].append(str(exc))
        return result
    files: dict[str, dict] = {}
    required = contract["inventory"]["required_inputs"]
    for name in required:
        path = audit / name
        try:
            require(path.is_file(), f"missing required evidence: {name}")
            value = json.loads(path.read_text(encoding="utf-8"))
            require(isinstance(value, dict) and value.get("schema") == 1 and value.get("round") == "v9.9.3", f"{name}: stale schema or round")
            files[name] = value
        except (InvalidEvidence, OSError, ValueError) as exc:
            result["errors"].append(str(exc))
    baseline = files.get("baseline.json")
    if baseline is None:
        return result
    try:
        pinned = baseline.get("inventory")
        require(isinstance(pinned, dict) and set(pinned) == set(required) - {"baseline.json"}, "baseline: missing or extra evidence inventory hashes")
        identity = identities(root, baseline.get("artifacts"))
        require(baseline.get("exit_code") == 0 and type(baseline.get("exit_code")) is int, "baseline process not executed")
        for name in required:
            if name == "baseline.json":
                continue
            require(name in files and HEX.fullmatch(str(pinned[name])) is not None and digest(audit / name) == pinned[name], f"{name}: missing or substituted evidence hash")
            item = files[name]
            require(item.get("exit_code") == 0 and type(item.get("exit_code")) is int, f"{name}: process did not exit successfully")
            require(item.get("provenance") == identity, f"{name}: stale candidate/executable/source/dataset or policy")
        seeds = files["five-seed-evaluation.json"].get("seeds")
        require(isinstance(seeds, list) and len(seeds) == 5, "five-seed inventory incomplete")
        for seed in seeds:
            require(isinstance(seed, dict) and isinstance(seed.get("candidate"), dict), "missing seed candidate")
            artifact(root, seed["candidate"], "seed candidate")
            require(seed["candidate"]["path"].startswith("models/frozen/v9.9.3/candidates/"), "old five-seed candidate")
            require(seed.get("executable") == identity["executable"] and seed.get("source") == identity["source"] and seed.get("datasets") == identity["datasets"] and seed.get("policy") == identity["policy"], "seed provenance mismatch")
        require(identity["candidate"] in [seed["candidate"] for seed in seeds],
                "locked candidate is not one of the five evaluated seeds")
        snapshot = baseline.get("source_snapshot")
        require(isinstance(snapshot, dict) and snapshot.get("sha256") == source_snapshot(root),
                "baseline: complete source snapshot identity mismatch")
    except (InvalidEvidence, KeyError, TypeError, OSError) as exc:
        result["errors"].append(str(exc))
        return result
    # Engineering results are computed and reported separately. They gate global
    # acceptance but must never erase an otherwise valid scientific measurement.
    try:
        result["engineering_checks"] = engineering_checks(root, files["regression.json"])
    except (InvalidEvidence, KeyError, TypeError, OSError) as exc:
        result["engineering_errors"] = [str(exc)]
    for entry in gates:
        gate = entry["id"]
        try:
            evidence = files[entry["source"]]
            if not evidence.get("observations", {}).get(gate):
                # No raw observations means unmeasured, not invalid evidence: the
                # gate stays null and the reason is reported separately.
                result["gates"][gate] = {"measured": None, "passed": None,
                                         "threshold": entry["threshold"],
                                         "reason": "unmeasured: no raw observations"}
                continue
            rows = source_rows(evidence, gate)
            expected_partitions = {
                "D01": "regression", "D02": "regression", "D03": "regression", "D05": "regression",
                "D06": "independent_development_holdout", "D07": "independent_development_holdout",
                "D08": "regression", "D09": "regression", "D10": "regression",
                "R09": "regression", "D04": "controlled",
            }
            if gate in expected_partitions:
                require(evidence["partition"] == expected_partitions[gate],
                        f"{gate}: wrong evaluation partition")
            expected = baseline.get("suite_inventory", {}).get(gate)
            require(isinstance(expected, dict), f"{gate}: missing frozen suite inventory")
            require(type(expected.get("count")) is int and expected["count"] > 0
                    and len(rows) == expected["count"], f"{gate}: incomplete denominator")
            require(expected.get("item_ids_sha256") == item_inventory_digest(rows),
                    f"{gate}: item inventory differs from pinned evaluation suite")
            bindings = expected.get("datasets")
            require(isinstance(bindings, list) and bindings, f"{gate}: missing dataset binding")
            bound = {}
            for binding in bindings:
                require(isinstance(binding, dict) and isinstance(binding.get("path"), str)
                        and isinstance(binding.get("sha256"), str), f"{gate}: invalid dataset binding")
                bound[binding["path"]] = binding["sha256"]
            require(len(bound) == len(bindings), f"{gate}: duplicate dataset binding")
            if gate in GATE_DATASETS:
                require(tuple(sorted(bound)) == tuple(sorted(GATE_DATASETS[gate])),
                        f"{gate}: dataset inventory is not the registered corpus")
            registered = {ds["path"]: ds["sha256"] for ds in identity["datasets"]}
            for path, sha in bound.items():
                require(registered.get(path) == sha,
                        f"{gate}: dataset {path} is not pinned by the evaluation identity")
            if gate in {"G12", "G13"}:
                from v9_9_3_continual_inventory_c96 import GATE_INPUTS, validate_capture
                require(tuple(sorted(bound)) == GATE_INPUTS,
                        f"{gate}: continual dataset inventory mismatch")
                capture = evidence.get("continual_capture")
                require(isinstance(capture, dict) and set(capture) == {"report", "log"},
                        f"{gate}: missing source-bound continual capture")
                report_path, _ = artifact(root, capture["report"], "continual report")
                log_path, _ = artifact(root, capture["log"], "continual log")
                report = json.loads((root / report_path).read_text(encoding="utf-8"))
                checked = validate_capture(root, report, root / log_path,
                                           root / identity["candidate"]["path"],
                                           root / identity["executable"]["path"], snapshot["sha256"])
                require(rows == checked["observations"][gate],
                        f"{gate}: derived observations differ from captured process output")
            if gate in {"D01", "D02", "D03", "D08", "D09"}:
                from v9_9_3_capture_decisions_c101 import validate_capture
                capture = evidence.get("decisions_capture")
                require(isinstance(capture, dict) and set(capture) == {"report", "executable"},
                        f"{gate}: missing source-bound Decisions producer")
                report_path, _ = artifact(root, capture["report"], "Decisions capture")
                executable_path, _ = artifact(root, capture["executable"], "Decisions executable")
                checked = validate_capture(root, json.loads((root / report_path).read_text(encoding="utf-8")),
                                           root / identity["candidate"]["path"], root / executable_path,
                                           snapshot["sha256"])
                require(rows == checked[gate], f"{gate}: observations differ from captured Decisions output")
            if gate == "D04":
                from v9_9_3_controlled_grounding_c114 import INPUTS, validate_capture
                require(tuple(sorted(bound)) == INPUTS, "D04: controlled dataset inventory mismatch")
                capture = evidence.get("grounding_capture")
                require(isinstance(capture, dict) and set(capture) == {"report", "executable"},
                        "D04: missing controlled grounding producer")
                report_path, _ = artifact(root, capture["report"], "grounding capture")
                executable_path, _ = artifact(root, capture["executable"], "grounding executable")
                checked = validate_capture(root, json.loads((root / report_path).read_text(encoding="utf-8")),
                                           root / identity["candidate"]["path"], root / executable_path, snapshot["sha256"])
                require(rows == checked, "D04: observations differ from controlled capture")
            if gate == "R09":
                from v9_9_3_quantity_regression_c113 import validate_capture
                capture = evidence.get("quantity_capture")
                require(isinstance(capture, dict) and set(capture) == {"report", "log"},
                        "R09: missing source-bound quantity capture")
                raw_path, _ = artifact(root, capture["report"], "quantity report")
                log_path, _ = artifact(root, capture["log"], "quantity log")
                checked = validate_capture(root, json.loads((root / raw_path).read_text(encoding="utf-8")),
                                           root / log_path, root / identity["candidate"]["path"],
                                           root / identity["executable"]["path"], snapshot["sha256"])
                require(rows == checked, "R09: observations differ from registered captured quantity subset")
            if gate in GOLD_JOIN:
                path, text_field, label_field = GOLD_JOIN[gate]
                table = gold_table(root, path, text_field, label_field)
                require(table, f"{gate}: trusted gold source is empty")
                for row in rows:
                    key = row.get("query_sha256")
                    require(isinstance(key, str) and len(key) == 64,
                            f"{gate}: observation carries no item identity")
                    require(table.get(key) == row.get("gold"),
                            f"{gate}: gold for {row['id']} differs from the source dataset")
            if "count" in entry:
                require(len(rows) == entry["count"], f"{gate}: expected {entry['count']} items")
            if gate in {"D06", "D07"}:
                question_ids = {r.get("question_id") for r in rows} if gate == "D07" else {r["id"] for r in rows}
                require(len(question_ids) >= 300, f"{gate}: 300 independent human-reviewed questions required")
                result.setdefault("independent_review", {})["primitive_counts"] = independent_review(root, baseline, rows, identity, gate)
            measured = measure(gate, rows, evidence)
            require(finite_number(measured), f"{gate}: invalid metric")
            passed = {">=": lambda: measured >= entry["threshold"], "<=": lambda: measured <= entry["threshold"], "==": lambda: measured == entry["threshold"]}[entry["op"]]()
            if "min_correct" in entry:
                passed = round(measured * len(rows)) >= entry["min_correct"]
            is_count = gate in {"D08", "D09", "D10"}
            denominator = None if is_count or gate in {"G11", "G12"} else len(rows)
            if gate in {"G09", "G10", "R07"}:
                denominator = sum(r["accepted"] for r in rows)
            elif gate in {"R04", "R05", "D05"}:
                denominator = sum(r["resolved"] for r in rows)
            elif gate == "D03":
                denominator = sum(len(set(r["decisive_evidence_ids"])) for r in rows)
            numerator = None if denominator is None or gate == "R07" else round(measured * denominator)
            result["gates"][gate] = {"measured": measured, "passed": passed,
                                     "numerator": numerator, "denominator": denominator,
                                     "threshold": entry["threshold"]}
        except (InvalidEvidence, KeyError, TypeError, ValueError, ArithmeticError, OSError) as exc:
            result["errors"].append(f"{gate}: {exc}")
    related = (("D01", ("D02", "D03", "D05", "D08", "D09")),
               ("D06", ("D07",)))
    for anchor, companions in related:
        if result["gates"][anchor]["measured"] is None:
            continue
        question_file = "decisions-regression.json" if anchor == "D01" else "decisions-independent-evaluation.json"
        questions = files[question_file]["observations"][anchor]
        for gate in companions:
            if result["gates"][gate]["measured"] is None:
                continue
            related_file = "decisions-regression.json" if gate != "D07" else "decisions-independent-evaluation.json"
            try:
                compare_question_inventory(questions, files[related_file]["observations"][gate],
                                           citations=gate in {"D02", "D07"})
            except InvalidEvidence as exc:
                result["errors"].append(f"{anchor}/{gate}: {exc}")
    regression_rows = files["decisions-regression.json"].get("observations", {}).get("D01", [])
    independent_rows = files["decisions-independent-evaluation.json"].get("observations", {}).get("D06", [])
    if isinstance(regression_rows, list) and isinstance(independent_rows, list):
        regression_ids = {r.get("id") for r in regression_rows if isinstance(r, dict)}
        independent_ids = {r.get("id") for r in independent_rows if isinstance(r, dict)}
        if regression_ids & independent_ids:
            result["errors"].append("independent holdout overlaps regression item inventory")
    measured = [v for v in result["gates"].values() if v["measured"] is not None]
    result["summary"] = {
        "gates_total": len(result["gates"]),
        "gates_measured": len(measured),
        "gates_passed": sum(v["passed"] is True for v in measured),
        "gates_failed": sum(v["passed"] is False for v in measured),
        "gates_unmeasured": len(result["gates"]) - len(measured),
        "engineering_ok": not result.get("engineering_errors"),
        "evidence_ok": not result["errors"],
    }
    result["passed"] = (not result["errors"] and not result.get("engineering_errors")
                        and all(v["passed"] is True for v in result["gates"].values()))
    return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--evidence-dir", type=Path, help="Verify an isolated evidence bundle without replacing the historical audit")
    parser.add_argument("--output", type=Path, help="Write an honest fail-closed machine-readable result")
    args = parser.parse_args()
    result = verify(args.root, args.evidence_dir)
    text = json.dumps(result, indent=2, sort_keys=True)
    if args.output:
        args.output.write_text(text + "\n", encoding="utf-8")
    print(text)
    return 0 if result["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
