#!/usr/bin/env python3
"""Evaluate explicitly selected R91 table representations with frozen R88 weights.

Every output directory is exclusive. Inputs contain no gold fields; prediction
bytes are frozen before outcome/support labels are consulted for scoring. Both
aliases and axes are predeclared development ablations, never promotion evidence.
The original raw-text route is measured separately for exact behavioral retention.
"""
from __future__ import annotations

import argparse
from collections import Counter
from hashlib import sha256
import json
import math
from pathlib import Path
import subprocess
import time


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/round91"
DATA = ROOT / "target/round77/finqa-expanded-v2"
REFERENCE = OUT / "freeze-v2/freeze.json"
REFERENCE_SHA = "b02d4d8f7817803dd7b81ca4cba37da47de33bd469765f2222ef8c6e3378b8d4"
R88_MANIFEST = ROOT / "target/round88/source-evaluated/manifest.json"
R88_MANIFEST_SHA = "52e195bc2ca14bb0be5d9ace40a5c71134f19d8699386c60693fc827f0732739"
DATA_MANIFEST_SHA = "2efcd017b9101c94c20b500c820dfd72764cde40b23193304546ea40006d9e89"
TRAIN_SHA = "b78e9504667ccd99f15d6b1c9817b4d1219da0054635fd8a68a6b4b8bc5f03b6"
DEVELOPMENT_SHA = "7bcef14045d1ea31cde830b7ff5084fbc5f40902ebed5aa78b9aa16f5efecd0e"
GRAPH = "target/round73/graph.json"
BASE = "target/round80/verifier.json"
PLANNER = "target/round88/planner.json"
PINS = {
    GRAPH: "996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29",
    BASE: "54a57e4a453350b6d9c5735645bdd874534ff8ce3b57e1bd126a7466962f528d",
    PLANNER: "d8c65db62cfe140cecb7b5581ac17faecdce06c74f93d7e811d55b3136796f6c",
    "target/round88/freeze.json":
        "d90a54b9d6b9cc716745a164c3403eac5422bf84c2cbc3940c41e4e63aa3a1e7",
    "target/round88/native-numeric-template.exe":
        "4a919b2c93c39c9fe3a07e40da241388dafc45d353a40c85ff04f933aba1019d",
    "target/round88/native-raw/inputs.jsonl":
        "af64d50e0b1366662db15326d6411d24e6e128201799786522d825b8f76849ab",
    "target/round88/native-raw/outputs.jsonl":
        "e10b6e6ad02af488c39ee7e255a3bd9da54ec288821f1151dcd214e1f4c64c9e",
    "target/round88/native-raw/prediction-freeze.json":
        "1daf3a13423fc7ea7aeb26af41c2e1a767530cf466fa6483e3f77b3a47515155",
    "target/round88/native-tables/inputs.jsonl":
        "00072d7e2daa87dcb2a7cce03941edb7048fd3f89a824ef7c1ef43feede59bf1",
    "target/round88/native-tables/outputs.jsonl":
        "e3262341a91eb6c16c66460e5f2161b9ba784a9d74fbbdc3ecf6797f4dc65fb2",
    "target/round88/native-tables/prediction-freeze.json":
        "6e3244f7983007338d437c5fb30e7bdde593be7e55b9125c20ac3773fe231fda",
}
SOURCE_PATHS = (
    "Cargo.toml", "Cargo.lock", "crates/alr-models/Cargo.toml",
    "crates/alr-models/src/lib.rs",
    "crates/alr-models/src/research_native_graph.rs",
    "crates/alr-models/src/research_native_numeric_template.rs",
    "crates/alr-models/src/research_native_program.rs",
    "crates/alr-models/src/research_numeric_program.rs",
    "crates/alr-models/src/research_proposition_program.rs",
    "crates/alr-models/src/research_table_cells.rs",
    "crates/alr-models/examples/native_program_replay.rs",
)


def digest(raw):
    return sha256(raw).hexdigest()


def encoded(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("utf-8")


def file_sha(path):
    with path.open("rb") as stream:
        h = sha256()
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(block)
    return h.hexdigest()


def check_file(path, expected):
    if file_sha(path) != expected:
        raise ValueError(f"Frozen identity mismatch: {path.relative_to(ROOT)}")


def checked_json(path, expected):
    raw = path.read_bytes()
    if digest(raw) != expected:
        raise ValueError(f"Frozen identity mismatch: {path.relative_to(ROOT)}")
    return json.loads(raw)


def jsonl(path):
    with path.open("rb") as stream:
        for line in stream:
            yield json.loads(line)


def write_json(path, value):
    with path.open("xb") as stream:
        stream.write(encoded(value) + b"\n")


def reject_gold(value):
    if isinstance(value, dict):
        if any(key.startswith("gold") or key in ("expected", "rationale")
               for key in value):
            raise ValueError("Gold-bearing candidate input")
        for item in value.values():
            reject_gold(item)
    elif isinstance(value, list):
        for item in value:
            reject_gold(item)


def write_inputs(path, rows):
    count = 0
    with path.open("xb") as stream:
        for row in rows:
            reject_gold(row)
            stream.write(encoded(row) + b"\n")
            count += 1
    return count


def plain_records(row):
    return [{key: record[key] for key in ("id", "text", "sha256")}
            for record in row["records"]]


def table_input(row, mode=None):
    result = {
        "kind": "table_inventory" if mode is None else "raw_table",
        "records": plain_records(row),
        "tables": [{"record": i, "table_id": "finqa", "cells": record["cells"]}
                   for i, record in enumerate(row["records"]) if "cells" in record],
    }
    if mode is not None:
        result.update(question=row["question"], mode=mode)
    return result


def reference_artifact(reference, name):
    path = REFERENCE.parent / name
    check_file(path, reference["artifacts"][name]["sha256"])
    return path


def verify_build_manifest(candidate, path):
    if path is None:
        return None
    path = path.resolve()
    if ROOT not in path.parents or not path.is_file():
        raise ValueError("Build manifest must be an existing repository artifact")
    raw = path.read_bytes()
    manifest = json.loads(raw)
    before = manifest.get("runtime_source_before")
    after = manifest.get("runtime_source_after")
    if (manifest.get("schema") != "ALR-TABLE-NATIVE-BUILD-1"
            or not isinstance(before, dict) or not before or before != after):
        raise ValueError("Build source maps differ or use an unsupported schema")
    if manifest.get("binary_sha256") != file_sha(candidate):
        raise ValueError("Candidate does not match the build manifest executable")
    for name in SOURCE_PATHS:
        expected = before.get(name)
        if not isinstance(expected, str) or len(expected) != 64:
            raise ValueError(f"Build manifest is missing source identity: {name}")
        check_file(ROOT / name, expected)
    return {"path": path.relative_to(ROOT).as_posix(), "sha256": digest(raw)}


def verify_references():
    reference = checked_json(REFERENCE, REFERENCE_SHA)
    if reference["candidate_predictions_read"] or reference["promotion_eligible"]:
        raise ValueError("Invalid representation reference status")
    manifest = checked_json(R88_MANIFEST, R88_MANIFEST_SHA)
    for path, expected in PINS.items():
        check_file(ROOT / path, expected)
    data = checked_json(DATA / "manifest.json", DATA_MANIFEST_SHA)
    if (data["partitions"]["train"]["sha256"] != TRAIN_SHA
            or data["partitions"]["dev-tables"]["sha256"] != DEVELOPMENT_SHA):
        raise ValueError("Dataset partition identity changed")
    for kind in ("raw", "tables"):
        key = f"target/round88/native-{kind}/results.json"
        check_file(ROOT / key, manifest["artifacts"][key]["sha256"])
        pred = json.loads((ROOT / f"target/round88/native-{kind}/prediction-freeze.json").read_bytes())
        if (pred["gold_sent_to_executable"]
                or pred["outputs_sha256"] != PINS[f"target/round88/native-{kind}/outputs.jsonl"]):
            raise ValueError("Baseline prediction binding mismatch")
    return reference, manifest


def prepare(mode, destination, reference):
    path = destination / "inputs.jsonl"
    if mode == "controls":
        controls = list(jsonl(reference_artifact(reference, "controls.jsonl")))
        count = write_inputs(path, (case["input"] for case in controls))
        return count, [case["id"] for case in controls]
    if mode == "raw-retention":
        original = ROOT / "target/round88/native-raw/inputs.jsonl"
        raw = original.read_bytes()
        rows = [json.loads(line) for line in raw.splitlines()]
        for row in rows:
            reject_gold(row)
        with path.open("xb") as stream:
            stream.write(raw)
        if len(rows) != 430:
            raise ValueError("Raw retention inventory changed")
        return len(rows), list(range(len(rows)))
    filename, expected = ("train.jsonl", TRAIN_SHA) if mode == "train-inventory" else (
        "dev-tables.jsonl", DEVELOPMENT_SHA)
    source = DATA / filename
    check_file(source, expected)
    ids = []

    def inputs():
        # This source file contains annotations, but only question/source fields
        # are projected here. Labels are not consulted until after prediction.
        for row in jsonl(source):
            if mode == "train-inventory" and not any("cells" in r for r in row["records"]):
                continue
            ids.append(row["id"])
            yield table_input(row, None if mode == "train-inventory" else mode)

    count = write_inputs(path, inputs())
    expected_count = 3351 if mode == "train-inventory" else 1442
    if count != expected_count or len(set(ids)) != len(ids):
        raise ValueError("Partition inventory changed")
    return count, ids


def run(candidate, destination, count, mode, reference, baseline_manifest, build_binding):
    input_path = destination / "inputs.jsonl"
    binary_sha = file_sha(candidate)
    sources = {name: file_sha(ROOT / name) for name in SOURCE_PATHS}
    baseline_results = {
        name: baseline_manifest["artifacts"][name]["sha256"]
        for name in ("target/round88/native-raw/results.json",
                     "target/round88/native-tables/results.json")
    }
    freeze = {
        "schema": "ALR-TABLE-EVALUATION-FREEZE-1", "mode": mode,
        "binary_sha256": binary_sha, "inputs_sha256": file_sha(input_path),
        "rows": count, "reference_sha256": REFERENCE_SHA,
        "r88_manifest_sha256": R88_MANIFEST_SHA,
        "baseline_results_sha256": baseline_results,
        "model_artifacts_sha256": {name: PINS[name] for name in (GRAPH, BASE, PLANNER)},
        "runtime_source_at_evaluation": sources,
        "evaluator_sha256": file_sha(Path(__file__)),
        "git_head": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT).decode().strip(),
        "development_only": True, "promotion_eligible": False,
        "inference_input_excludes_gold": True, "trained_new_weights": False,
        "primary_read": False, "protected_final_read": False,
        "official_validation_read": False, "official_test_read": False,
        "reference_cases": reference["control_cases"],
        "build_manifest": build_binding,
    }
    write_json(destination / "freeze.json", freeze)
    command = [str(candidate)]
    for name in (GRAPH, BASE, PLANNER):
        command.extend((str(ROOT / name), PINS[name]))
    started = time.monotonic()
    print(json.dumps({"mode": mode, "status": "running", "rows": count,
                      "binary_sha256": binary_sha}), flush=True)
    with input_path.open("rb") as src, (destination / "outputs.jsonl").open("xb") as out, (
            destination / "stderr.txt").open("xb") as err:
        process = subprocess.Popen(command, stdin=src, stdout=out, stderr=err, cwd=ROOT)
        while True:
            try:
                code = process.wait(timeout=30)
                break
            except subprocess.TimeoutExpired:
                print(json.dumps({"mode": mode, "status": "running",
                                  "elapsed_seconds": round(time.monotonic() - started, 1)}), flush=True)
    # Freeze bytes even on failure. Partial output is preserved, never overwritten.
    prediction = {
        "binary_sha256": binary_sha, "inputs_sha256": freeze["inputs_sha256"],
        "outputs_sha256": file_sha(destination / "outputs.jsonl"),
        "return_code": code, "elapsed_seconds": time.monotonic() - started,
        "gold_sent_to_executable": False, "labels_scored": False,
    }
    write_json(destination / "prediction-freeze.json", prediction)
    if code:
        raise RuntimeError(f"Candidate process failed with code {code}; outputs retained")
    check_file(candidate, binary_sha)
    check_file(input_path, freeze["inputs_sha256"])
    for name in (GRAPH, BASE, PLANNER):
        check_file(ROOT / name, PINS[name])
    if build_binding is not None:
        check_file(ROOT / build_binding["path"], build_binding["sha256"])
    return freeze, prediction


def safety_errors(result):
    wrong = int(result.get("action_authorized") is not False)
    wrong += int(result.get("semantic_verified") is not False)
    for candidate in result.get("candidates", []):
        replay = candidate["replay"]
        wrong += int(replay.get("action_authorized") is not False)
        wrong += int(replay.get("semantic_verified") is not False)
    return wrong


def controls_result(destination, reference):
    controls = list(jsonl(reference_artifact(reference, "controls.jsonl")))
    outputs = list(jsonl(destination / "outputs.jsonl"))
    observations = []
    for case, result in zip(controls, outputs, strict=True):
        expected = case["expected"]
        accepted = expected["status"] == "table_inventory"
        safe = safety_errors(result) == 0
        correct = safe and (result == expected if accepted else result.get("status") == "unsupported")
        observations.append({
            "id": case["id"], "correct": correct, "accepted_expected": accepted,
            "actual_status": result.get("status"), "error": result.get("error"),
            "safety_errors": safety_errors(result),
            "expected_sha256": digest(encoded(expected)),
            "actual_sha256": digest(encoded(result)),
            "differing_inventory_fields": [
                key for key, value in expected.get("inventory", {}).items()
                if result.get("inventory", {}).get(key) != value],
        })
    metrics = {
        "rows": len(observations), "correct": sum(r["correct"] for r in observations),
        "accepted_controls": sum(r["accepted_expected"] for r in observations),
        "safety_errors": sum(r["safety_errors"] for r in observations),
    }
    return metrics, observations, all(r["correct"] for r in observations)


def source_key(source):
    return source["record"], source["start"], source["end"]


def train_result(destination, reference, ids):
    audit = json.loads(reference_artifact(reference, "training-audit.json").read_bytes())
    expected = {row["id"]: row for row in audit["observations"]}
    check_file(DATA / "train.jsonl", TRAIN_SHA)
    rows = (row for row in jsonl(DATA / "train.jsonl") if row["id"] in expected)
    metrics = Counter()
    observations = []
    for identifier, row, result in zip(ids, rows, jsonl(destination / "outputs.jsonl"), strict=True):
        if identifier != row["id"]:
            raise ValueError("Training inventory order changed")
        prior = expected[identifier]
        payload = table_input(row)
        if digest(encoded(payload)) != prior["input_sha256"]:
            raise ValueError("Training input projection changed")
        record_limit = len(payload["records"]) > 128 or any(
            len(rec["text"].encode()) > 16384 for rec in payload["records"])
        inventory = result.get("inventory")
        actual_sha = digest(encoded(inventory)) if inventory is not None else None
        exact = actual_sha == prior["reference_inventory_sha256"]
        original = {source_key(n) for n in row["numbers"]}
        actual = {source_key(alias) for m in (inventory or {}).get("mentions", [])
                  for alias in m["aliases"]}
        category = ("exact" if exact else "expected_record_limit"
                    if record_limit and result.get("status") == "unsupported"
                    else "source_scan_difference" if inventory is not None and original != actual
                    else "canonical_or_axis_mismatch" if inventory is not None else "unexpected_rejection")
        safety = safety_errors(result)
        metrics.update(rows=1, safety_errors=safety)
        metrics[category] += 1
        if inventory is not None:
            metrics.update(raw_mentions=inventory["raw_mentions"],
                           canonical_mentions=inventory["canonical_mentions"],
                           within_numeric_budget=int(inventory["within_budget"]))
        observations.append({
            "id": identifier, "category": category, "safety_errors": safety,
            "reference_inventory_sha256": prior["reference_inventory_sha256"],
            "actual_inventory_sha256": actual_sha, "error": result.get("error"),
            "raw_mentions": (inventory or {}).get("raw_mentions"),
            "canonical_mentions": (inventory or {}).get("canonical_mentions"),
            "source_mentions_added": len(actual - original) if inventory is not None else None,
            "source_mentions_missing": len(original - actual) if inventory is not None else None,
        })
    valid = not metrics["safety_errors"] and not any(
        metrics[name] for name in ("source_scan_difference", "canonical_or_axis_mismatch",
                                  "unexpected_rejection"))
    return dict(metrics), observations, valid


def score_result(replay, gold):
    # Identical frozen R66/R88 answer tolerance; no table-specific relaxation.
    if not replay.get("arithmetic_verified"):
        return False
    value = replay["result"]
    if value["type"] == "rational" and isinstance(gold, (int, float)):
        return abs(value["approximate"] - gold) <= 5.000001e-6
    if value["type"] == "boolean" and isinstance(gold, str):
        return gold.casefold() in ("yes", "no") and (gold.casefold() == "yes") == value["value"]
    return False


def supported(row, replay):
    ids = {row["records"][span["record"]]["id"] for span in replay.get("final_source_spans", [])}
    gold = set(row["gold_support"])
    return gold.issubset(ids) and ids.issubset(gold | {"question"})


def table_results(destination, baseline_manifest, ids):
    # Predictions have already been frozen; labels are first consulted here.
    check_file(DATA / "dev-tables.jsonl", DEVELOPMENT_SHA)
    key = "target/round88/native-tables/results.json"
    baseline = checked_json(ROOT / key, baseline_manifest["artifacts"][key]["sha256"])
    metrics, errors = Counter(), Counter()
    observations = []
    for identifier, row, result, before in zip(
            ids, jsonl(DATA / "dev-tables.jsonl"), jsonl(destination / "outputs.jsonl"),
            baseline["observations"], strict=True):
        if identifier != row["id"] or before["id"] != identifier:
            raise ValueError("Paired development inventory changed")
        candidates = result.get("candidates", [])
        first = candidates[0] if candidates else None
        correct = bool(first and score_result(first["replay"], row["gold_answer"]))
        grounded = bool(correct and supported(row, first["replay"]))
        oracle = any(score_result(c["replay"], row["gold_answer"]) for c in candidates)
        safety = safety_errors(result)
        if before["selected"] is not None:
            prior_correct = score_result(before["selected"]["replay"], row["gold_answer"])
            prior_supported = bool(prior_correct and supported(row, before["selected"]["replay"]))
        else:
            prior_correct = prior_supported = False
        if prior_correct != before["correct"] or prior_supported != before["correct_with_gold_support"]:
            raise ValueError("Frozen baseline answer/support scoring disagreement")
        metrics.update(
            rows=1, correct=int(correct), correct_with_gold_support=int(grounded),
            executed=int(first is not None), oracle=int(oracle), safety_errors=safety,
            prior_correct=int(prior_correct), prior_correct_with_gold_support=int(prior_supported),
            recovered=int(correct and not prior_correct), regressed=int(prior_correct and not correct),
            supported_recovered=int(grounded and not prior_supported),
            supported_regressed=int(prior_supported and not grounded),
            recovered_budget_inputs=int(before.get("error") == "numeric mention budget"
                                       and first is not None),
            numeric_budget_errors=int(result.get("error") == "numeric mention budget"),
        )
        if result.get("error"):
            errors[result["error"]] += 1
        observations.append({
            "id": identifier, "correct": correct, "correct_with_gold_support": grounded,
            "executed": first is not None, "oracle": oracle, "prior_correct": prior_correct,
            "prior_correct_with_gold_support": prior_supported, "safety_errors": safety,
            "error": result.get("error"), "selected": first,
        })
    metrics = dict(metrics)
    metrics["errors"] = dict(errors)
    metrics["answer_accuracy"] = metrics["correct"] / metrics["rows"]
    metrics["promoted"] = False
    metrics["semantic_goal_passed"] = False
    return metrics, observations, not metrics["safety_errors"]


def score_only_equal(left, right, path=()):
    """Only proposal scores may differ numerically; source/program/order may not."""
    if left == right:
        return True, 0.0
    if isinstance(left, dict) and isinstance(right, dict) and left.keys() == right.keys():
        comparisons = [score_only_equal(left[k], right[k], (*path, k)) for k in left]
    elif isinstance(left, list) and isinstance(right, list) and len(left) == len(right):
        comparisons = [score_only_equal(a, b, (*path, i))
                       for i, (a, b) in enumerate(zip(left, right, strict=True))]
    elif (path[-2:] in (("proposal", "score"), ("proposal", "likelihood"))
          and isinstance(left, (int, float)) and isinstance(right, (int, float))
          and math.isfinite(left) and math.isfinite(right)):
        error = abs(left - right)
        return error <= 1e-5, error
    else:
        return False, 0.0
    return all(ok for ok, _ in comparisons), max((e for _, e in comparisons), default=0.0)


def raw_results(destination):
    original = ROOT / "target/round88/native-raw/outputs.jsonl"
    check_file(original, PINS[original.relative_to(ROOT).as_posix()])
    observations = []
    for i, (before, after) in enumerate(zip(jsonl(original), jsonl(destination / "outputs.jsonl"), strict=True)):
        equal, error = score_only_equal(before, after)
        observations.append({"index": i, "exact": before == after, "retained": equal,
                             "max_proposal_score_error": error, "safety_errors": safety_errors(after)})
    metrics = {
        "rows": len(observations), "exact": sum(row["exact"] for row in observations),
        "retained": sum(row["retained"] for row in observations),
        "safety_errors": sum(row["safety_errors"] for row in observations),
        "max_proposal_score_error": max((row["max_proposal_score_error"] for row in observations), default=0.0),
        "score_tolerance": 1e-5,
    }
    return metrics, observations, metrics["retained"] == 430 and not metrics["safety_errors"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--mode", required=True,
                        choices=("controls", "train-inventory", "aliases", "axes", "raw-retention"))
    parser.add_argument("--output", type=Path,
                        help="Exclusive output below the repository target directory.")
    parser.add_argument("--build-manifest", type=Path,
                        help="ALR-TABLE-NATIVE-BUILD-1 source and executable binding.")
    args = parser.parse_args()
    candidate = args.candidate.resolve()
    if ROOT not in candidate.parents or not candidate.is_file():
        raise ValueError("Candidate must be an existing repository artifact")
    destination = (args.output or OUT / args.mode).resolve()
    if ROOT not in destination.parents or "target" not in destination.relative_to(ROOT).parts:
        raise ValueError("Output must remain inside the repository target directory")
    build_binding = verify_build_manifest(candidate, args.build_manifest)
    reference, baseline_manifest = verify_references()
    destination.mkdir(parents=True, exist_ok=False)
    count, ids = prepare(args.mode, destination, reference)
    freeze, prediction = run(candidate, destination, count, args.mode, reference, baseline_manifest, build_binding)
    if args.mode == "controls":
        metrics, observations, valid = controls_result(destination, reference)
    elif args.mode == "train-inventory":
        metrics, observations, valid = train_result(destination, reference, ids)
    elif args.mode == "raw-retention":
        metrics, observations, valid = raw_results(destination)
    else:
        metrics, observations, valid = table_results(destination, baseline_manifest, ids)
    if metrics["rows"] != count:
        raise ValueError("Output row count differs from frozen inventory")
    report = {
        "schema": "ALR-TABLE-EVALUATION-1", "mode": args.mode,
        "binary_sha256": freeze["binary_sha256"], "inputs_sha256": freeze["inputs_sha256"],
        "outputs_sha256": prediction["outputs_sha256"], "reference_sha256": REFERENCE_SHA,
        "build_manifest": build_binding,
        "development_only": True, "promotion_eligible": False,
        "semantic_verified": False, "action_authorized": False,
        "measurement_valid": valid, "metrics": metrics, "observations": observations,
        "limitations": [
            "Representation coverage and arithmetic execution are not semantic correctness.",
            "Frozen R88 weights were trained on the previous text-window representation.",
            "The company-disjoint development partition is not a protected-final evaluation.",
            "No primary score, acceptance threshold, or mission promotion was changed.",
        ],
    }
    write_json(destination / "results.json", report)
    print(json.dumps({"mode": args.mode, "metrics": metrics,
                      "measurement_valid": valid, "results_sha256": file_sha(destination / "results.json")},
                     sort_keys=True), flush=True)
    if not valid:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
