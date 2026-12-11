#!/usr/bin/env python3
"""Native evaluation of a separately selected canonical-axes numeric planner.

The model is frozen before any development run. Prediction bytes are frozen
before answer, support or program annotations are used. Existing R88/R91 cases
are reused development comparisons, never unseen qualification evidence.
New weights on the 430 text cases measure transfer and paired regressions;
they do not constitute the old-weight byte-identical runtime retention test.
"""
from __future__ import annotations

import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import time

import v9_9_3_eval_table_round91 as prior
from v9_9_3_alias_template_audit_round91 import SourceAliases


ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "target/round92"
REPRESENTATION = {"schema": "ALR-NUMERIC-TABLE-REPRESENTATION-1", "mode": "axes"}
SELECTION_RULE = "maximize_correct_with_annotated_support_then_correct_then_earliest_step"
GRAPH = "target/round73/graph.json"
BASE = "target/round80/verifier.json"
OLD_PLANNER = "target/round88/planner.json"
TABLE_DATA = "target/round77/finqa-expanded-v2/dev-tables.jsonl"
TEXT_DATA = "target/round65/finqa/dev-text.jsonl"
TABLE_INPUT = "target/round91/axes/inputs.jsonl"
TEXT_INPUT = "target/round88/native-raw/inputs.jsonl"
PINS = {
    GRAPH: "996e163c0d785b835559e20e8edd09b26fc8afd5992e13e0694eeb67fe1d7a29",
    BASE: "54a57e4a453350b6d9c5735645bdd874534ff8ce3b57e1bd126a7466962f528d",
    OLD_PLANNER: "d8c65db62cfe140cecb7b5581ac17faecdce06c74f93d7e811d55b3136796f6c",
    "target/round77/finqa-expanded-v2/manifest.json":
        "2efcd017b9101c94c20b500c820dfd72764cde40b23193304546ea40006d9e89",
    "target/round77/finqa-expanded-v2/train.jsonl":
        "b78e9504667ccd99f15d6b1c9817b4d1219da0054635fd8a68a6b4b8bc5f03b6",
    TABLE_DATA: "7bcef14045d1ea31cde830b7ff5084fbc5f40902ebed5aa78b9aa16f5efecd0e",
    "target/round65/finqa/manifest.json":
        "80654cf25f33a1bb2f4688bf2b4a5d8ec46ee80ae3f97c554dab09f463780d28",
    TEXT_DATA: "cdc0f9fb43b7379e74d50156469e0efa5ea3d0ac750956061270f856dfd88fc4",
    TABLE_INPUT: "cb6597a3af52d675f3df49edb40ab5bac5ba738c141503a5e9c226f865478df6",
    TEXT_INPUT: "af64d50e0b1366662db15326d6411d24e6e128201799786522d825b8f76849ab",
    "target/round88/native-tables/outputs.jsonl":
        "e3262341a91eb6c16c66460e5f2161b9ba784a9d74fbbdc3ecf6797f4dc65fb2",
    "target/round91/aliases/outputs.jsonl":
        "f7054af0625c9eaf86721255454f9a0c5849c061175bfed19abfb3d0970746b9",
    "target/round91/axes/outputs.jsonl":
        "800ea72f6d7c788d657588a391a139a5ec04cd15a8becd9c5de78d367880836d",
    "target/round88/native-raw/outputs.jsonl":
        "e10b6e6ad02af488c39ee7e255a3bd9da54ec288821f1151dcd214e1f4c64c9e",
    "scripts/v9_9_3_eval_table_round91.py":
        "fbf89c8c84328d745931e86daa362fdfbd06a916f303121a6b604a2de13f81c6",
    "scripts/v9_9_3_alias_template_audit_round91.py":
        "6b677f298e6f02e1bff3c9941a9c6ddef6be1f6719d90d4b1dc4af5496987684",
}
BASELINES = {
    "tables": {
        "r88_raw_tables": "target/round88/native-tables/outputs.jsonl",
        "r91_aliases": "target/round91/aliases/outputs.jsonl",
        "r91_axes": "target/round91/axes/outputs.jsonl",
    },
    "text-transfer": {"r88_raw_text": "target/round88/native-raw/outputs.jsonl"},
}
OPS = ("add", "subtract", "multiply", "divide", "greater")
CONSTANTS = (0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, -1, 100, 1000, 100000, 1000000)
METRICS = (
    "rows", "executed", "correct", "correct_with_annotated_support",
    "beam_numeric_answer", "beam_answer_with_annotated_support", "safety_errors",
    "annotations_available", "annotated_canonical_signature_in_dictionary",
    "selected_annotation_shape_match", "selected_annotation_binding_match",
    "beam_annotation_shape_match", "beam_annotation_binding_match",
    "annotation_diagnostic_unavailable",
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(raw):
    return sha256(raw).hexdigest()


def repo_path(value, *, existing=True):
    path = Path(value)
    if not path.is_absolute():
        path = ROOT / path
    path = path.resolve()
    require(ROOT in path.parents, "Artifact must remain inside the repository")
    if existing:
        require(path.is_file(), f"Missing artifact: {path.relative_to(ROOT)}")
    return path


def reference(path, expected=None):
    path = repo_path(path)
    prior.check_file(path, expected or PINS[path.relative_to(ROOT).as_posix()])
    return path


def checked_json(path, expected):
    return json.loads(reference(path, expected).read_bytes())


def binding(path):
    return {"path": path.relative_to(ROOT).as_posix(), "sha256": prior.file_sha(path)}


def shape_tuple(value):
    return tuple((op, tuple(a), tuple(b)) for op, a, b in value)


def split_partition(company):
    return "selection" if int(digest(("r92-selection:" + company).encode())[:8], 16) % 5 == 0 else "fit"


def verify_training(path, expected, candidate):
    freeze = checked_json(path, expected)
    require(freeze.get("schema") == "ALR-TABLE-TRAINING-92"
            and freeze.get("mode") == "axes"
            and freeze.get("representation_schema") == REPRESENTATION["schema"],
            "Wrong training schema or representation")
    require(freeze.get("initialization") == "fresh"
            and freeze.get("templates_fit_only") is True
            and freeze.get("selected_before_development") is True
            and freeze.get("development_used_for_selection") is False,
            "Training/selection isolation is not declared")
    require(freeze.get("graph_sha256") == PINS[GRAPH], "Training encoder mismatch")
    require(freeze.get("selection_rule") == SELECTION_RULE, "Frozen model-selection rule mismatch")
    for flag in ("primary_read", "protected_final_read", "official_validation_read", "official_test_read"):
        require(freeze.get(flag) is False, f"Missing or unexpected training partition access: {flag}")
    planner_path = reference(freeze["planner_path"], freeze["planner_sha256"])
    weights_path = reference(freeze["weights_path"], freeze["weights_sha256"])
    cache_path = reference(freeze["cache_manifest_path"], freeze["cache_manifest_sha256"])
    cache = json.loads(cache_path.read_bytes())
    require(cache.get("schema") == "ALR-NUMERIC-TABLE-TRAINING-CACHE-1"
            and cache.get("feature_schema") == "ALR-NUMERIC-TABLE-AXES-FEATURES-1",
            "Training cache representation mismatch")
    require(cache.get("source_manifest_sha256") == PINS["target/round77/finqa-expanded-v2/manifest.json"]
            and cache.get("training_source_sha256") == PINS["target/round77/finqa-expanded-v2/train.jsonl"],
            "Training cache dataset identity mismatch")
    source_hashes = freeze.get("training_source_hashes")
    require(isinstance(source_hashes, dict) and source_hashes,
            "Missing training source bindings")
    for name, sha in source_hashes.items():
        reference(name, sha)
    source_ids = {row["id"]: row["company"] for row in prior.jsonl(
        ROOT / "target/round77/finqa-expanded-v2/train.jsonl")}
    actual = {}
    for part in ("fit", "selection"):
        partition = cache["partitions"][part]
        cache_ids, companies = partition["ids"], partition["companies"]
        require(len(cache_ids) == len(set(cache_ids)) and cache_ids,
                f"Empty or duplicate {part} cache IDs")
        require(len(companies) == len(set(companies)) and companies,
                f"Empty or duplicate {part} cache companies")
        require({identifier.split("/", 1)[0] for identifier in cache_ids} == set(companies),
                f"Cache ID/company mismatch: {part}")
        require(all(source_ids.get(identifier) == identifier.split("/", 1)[0] for identifier in cache_ids),
                f"Cache contains an ID outside the original training source: {part}")
        require(all(split_partition(company) == part for company in companies),
                f"Frozen company split rule mismatch: {part}")
        used = freeze[f"{part}_ids"]
        require(used and len(used) == len(set(used)) and set(used) <= set(cache_ids),
                f"Actual {part} IDs are not a unique subset of the cache partition")
        actual[part] = {"ids": set(used), "companies": {i.split("/", 1)[0] for i in used}}
    require(not actual["fit"]["ids"] & actual["selection"]["ids"]
            and not actual["fit"]["companies"] & actual["selection"]["companies"],
            "Fit and selection overlap")
    require(not set(cache["partitions"]["fit"]["ids"]) & set(cache["partitions"]["selection"]["ids"])
            and not set(cache["partitions"]["fit"]["companies"]) & set(cache["partitions"]["selection"]["companies"]),
            "Cache partitions overlap")
    planner = json.loads(planner_path.read_bytes())
    require(planner.get("schema") == "ALR-NATIVE-NUMERIC-TEMPLATE-1"
            and planner.get("graph_sha256") == PINS[GRAPH]
            and planner.get("representation") == REPRESENTATION,
            "Planner schema, encoder or explicit representation guard mismatch")
    templates = {shape_tuple(shape) for shape in planner["templates"]}
    require(1 <= len(templates) <= 1024 and len(templates) == len(planner["templates"]),
            "Invalid or repeated template inventory")
    require(freeze["planner_sha256"] != "d8c65db62cfe140cecb7b5581ac17faecdce06c74f93d7e811d55b3136796f6c",
            "R92 cannot reuse the R88 planner as newly trained weights")
    model = {
        "training_freeze": {"path": path.relative_to(ROOT).as_posix(), "sha256": expected},
        "planner": binding(planner_path), "weights": binding(weights_path),
        "cache_manifest": binding(cache_path), "training_source_hashes": source_hashes,
        "selection_rule": freeze["selection_rule"],
        "actual_partitions": {
            part: {"rows": len(value["ids"]), "companies": len(value["companies"]),
                   "ids_sha256": digest(prior.encoded(sorted(value["ids"]))),
                   "companies_sha256": digest(prior.encoded(sorted(value["companies"])))}
            for part, value in actual.items()
        },
        "templates": len(templates), "initialization": "fresh", "templates_fit_only": True,
        "training_source_manifest_sha256": cache["source_manifest_sha256"],
        "training_partition_sha256": cache["training_source_sha256"],
    }
    require("feature_parity_path" in freeze and "feature_parity_sha256" in freeze,
            "Missing required native feature/scorer parity binding")
    parity_path = reference(freeze["feature_parity_path"], freeze["feature_parity_sha256"])
    parity = json.loads(parity_path.read_bytes())
    parity_rows = parity.get("rows")
    require(parity.get("schema") == "ALR-TABLE-NATIVE-PARITY-92"
            and parity.get("passed") is True
            and isinstance(parity_rows, int) and not isinstance(parity_rows, bool) and parity_rows > 0
            and parity.get("training_fit_cases_only") is True,
            "Native parity did not pass on a nonempty fit-only inventory")
    require(parity.get("planner_sha256") == freeze["planner_sha256"]
            and parity.get("weights_sha256") == freeze["weights_sha256"]
            and parity.get("binary_sha256") == prior.file_sha(candidate),
            "Native parity model or candidate identity mismatch")
    observations = parity.get("observations")
    require(isinstance(observations, list) and len(observations) == parity_rows
            and all(row.get("passed") is True and row.get("id") in actual["fit"]["ids"]
                    for row in observations),
            "Native parity observations are not passing actual-fit cases")
    require(len({row["id"] for row in observations}) == parity_rows,
            "Native parity inventory contains duplicate cases")
    model["feature_parity"] = binding(parity_path)
    return freeze, model, actual, templates


def verify_build(candidate, manifest_path):
    manifest = json.loads(manifest_path.read_bytes())
    before = manifest.get("runtime_source_before")
    after = manifest.get("runtime_source_after")
    require(manifest.get("schema") == "ALR-TABLE-NATIVE-BUILD-1"
            and manifest.get("source_stable") is True and manifest.get("return_code") == 0
            and isinstance(before, dict) and before and before == after,
            "Invalid native build/source freeze")
    require(manifest.get("binary_sha256") == prior.file_sha(candidate), "Native build binary mismatch")
    require(set(prior.SOURCE_PATHS) <= before.keys(), "Native build source map is incomplete")
    for name, sha in before.items():
        reference(name, sha)
    return {**binding(manifest_path), "binary_sha256": manifest["binary_sha256"],
            "source_files": len(before), "runtime_sources": before}


def prepare(mode, destination, partitions):
    data_name = TABLE_DATA if mode == "tables" else TEXT_DATA
    source_name = TABLE_INPUT if mode == "tables" else TEXT_INPUT
    reference(data_name)
    source = reference(source_name)
    rows = []
    for row in prior.jsonl(ROOT / data_name):
        # Only source identity is projected before prediction. Outcome and
        # program annotations are accessed later by score(), after freezing.
        identifier, company = row["id"], row["company"]
        require(company == identifier.split("/", 1)[0], "Evaluation company identity mismatch")
        for part in partitions.values():
            require(identifier not in part["ids"] and company not in part["companies"],
                    "Evaluation overlaps fit or selection")
        rows.append(identifier)
    expected_count = 1442 if mode == "tables" else 430
    require(len(rows) == len(set(rows)) == expected_count, "Evaluation inventory changed")
    source_inputs = list(prior.jsonl(source))
    require(len(source_inputs) == expected_count, "Frozen input count changed")
    for frame in source_inputs:
        prior.reject_gold(frame)
        require(not frame.get("programs"), "Evaluation must generate, not receive supplied programs")
    path = destination / "inputs.jsonl"
    if mode == "tables":
        require(all(frame.get("kind") == "raw_table" and frame.get("mode") == "axes"
                    for frame in source_inputs), "Frozen axes input contract changed")
        with path.open("xb") as stream:
            stream.write(source.read_bytes())
    else:
        # The representation-bound planner uses the explicit table API even
        # for plain text. Empty layouts preserve the original text windows.
        transformed = []
        for frame in source_inputs:
            require(frame.get("kind") == "raw", "Frozen text input contract changed")
            transformed.append({"kind": "raw_table", "mode": "axes", "tables": [],
                                "records": frame["records"], "question": frame["question"]})
        prior.write_inputs(path, transformed)
    prior.write_json(destination / "inventory.json", {
        "ids": rows, "source_data": {"path": data_name, "sha256": PINS[data_name]},
        "frozen_input_source": {"path": source_name, "sha256": PINS[source_name]},
        "input_bytes_unchanged": mode == "tables", "source_records_and_questions_unchanged": True,
        "text_wrapper_change": None if mode == "tables" else "raw_table, mode=axes, tables=[]",
    })
    return rows, data_name


def run(candidate, destination, mode, count, model, build):
    input_path = destination / "inputs.jsonl"
    evaluator_source = prior.file_sha(Path(__file__))
    artifact_bindings = {
        **{name: PINS[name] for name in (GRAPH, BASE, OLD_PLANNER)},
        **{value["path"]: value["sha256"] for key, value in model.items()
           if key in ("training_freeze", "planner", "weights", "cache_manifest", "feature_parity")},
        **model["training_source_hashes"],
    }
    baseline_bindings = {name: PINS[name] for name in BASELINES[mode].values()}
    for name, sha in {**artifact_bindings, **baseline_bindings}.items():
        reference(name, sha)
    freeze = {
        "schema": "ALR-TABLE-EVALUATION-FREEZE-92", "mode": mode,
        "representation": REPRESENTATION, "binary": binding(candidate),
        "build_manifest": {key: value for key, value in build.items() if key != "runtime_sources"},
        "inputs_sha256": prior.file_sha(input_path),
        "inventory_sha256": prior.file_sha(destination / "inventory.json"),
        "rows": count,
        "model": model, "baseline_outputs": baseline_bindings,
        "evaluator_sha256": evaluator_source,
        "helper_sources": {name: PINS[name] for name in PINS if name.startswith("scripts/")},
        "development_only": True, "promotion_eligible": False,
        "selected_model_fixed_before_development": True, "inference_input_excludes_gold": True,
        "primary_read": False, "protected_final_read": False,
        "official_validation_read": False, "official_test_read": False,
        "base_verifier_role": "Loaded for schema/graph binding; learned verifier tensors are bypassed by template inference.",
    }
    prior.write_json(destination / "freeze.json", freeze)
    command = [str(candidate), str(ROOT / GRAPH), PINS[GRAPH], str(ROOT / BASE), PINS[BASE],
               str(ROOT / model["planner"]["path"]), model["planner"]["sha256"]]
    started = time.monotonic()
    print(json.dumps({"mode": mode, "rows": count, "status": "running",
                      "planner_sha256": model["planner"]["sha256"]}, sort_keys=True), flush=True)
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
    prediction = {
        "binary_sha256": freeze["binary"]["sha256"],
        "planner_sha256": model["planner"]["sha256"],
        "training_freeze_sha256": model["training_freeze"]["sha256"],
        "inputs_sha256": freeze["inputs_sha256"],
        "outputs_sha256": prior.file_sha(destination / "outputs.jsonl"),
        "return_code": code, "elapsed_seconds": time.monotonic() - started,
        "gold_sent_to_executable": False, "labels_scored": False,
    }
    prior.write_json(destination / "prediction-freeze.json", prediction)
    require(code == 0, f"Candidate exited {code}; partial outputs and freeze retained")
    reference(candidate, freeze["binary"]["sha256"])
    reference(input_path, freeze["inputs_sha256"])
    reference(destination / "inventory.json", freeze["inventory_sha256"])
    reference(ROOT / build["path"], build["sha256"])
    for name, sha in {**artifact_bindings, **baseline_bindings, **build["runtime_sources"]}.items():
        reference(name, sha)
    require(prior.file_sha(Path(__file__)) == evaluator_source, "Evaluator changed during native execution")
    for name in PINS:
        if name.startswith("scripts/"):
            reference(name)
    return freeze, prediction


def source_key(value):
    return value["record"], value["start"], value["end"]


def annotation(row):
    program = row.get("program")
    if not program:
        return None
    layouts = [{"record": i, "cells": record["cells"]}
               for i, record in enumerate(row["records"]) if "cells" in record]
    aliases = SourceAliases(prior.plain_records(row), layouts) if layouts else None
    memo = {}

    def remap(key):
        if key not in memo:
            record, start, end = key
            require(isinstance(record, int) and not isinstance(record, bool)
                    and 0 <= record < len(row["records"]), "Annotated record bounds")
            raw = row["records"][record]["text"].encode()
            require(0 <= start < end <= len(raw), "Annotated span bounds")
            raw[:start].decode("utf-8")
            raw[start:end].decode("utf-8")
            raw[end:].decode("utf-8")
            memo[key] = aliases.bind(key) if aliases else key
        return memo[key]

    slots, shape, allowed = {}, [], []
    for position, instruction in enumerate(program):
        require(instruction["op"] in OPS and len(instruction["args"]) == 2,
                "Unsupported annotated operation")
        args, groups = [], []
        for operand in instruction["args"]:
            if operand["kind"] == "number":
                require(all(isinstance(i, int) and not isinstance(i, bool)
                            and 0 <= i < len(row["numbers"]) for i in operand["pointers"]),
                        "Annotated numeric pointer bounds")
                alternatives = frozenset(remap(source_key(row["numbers"][i])) for i in operand["pointers"])
                require(bool(alternatives), "Empty annotated operand alternatives")
                args.append((0, slots.setdefault(alternatives, len(slots))))
                groups.append(alternatives)
            elif operand["kind"] == "constant":
                args.append((1, CONSTANTS.index(operand["value"])))
                groups.append(None)
            elif operand["kind"] == "step":
                require(0 <= operand["index"] < position, "Invalid annotated step dependency")
                args.append((2, operand["index"]))
                groups.append(None)
            else:
                raise ValueError("Unsupported annotated operand")
        shape.append((OPS.index(instruction["op"]), *args))
        allowed.append(groups)
    return {"shape": tuple(shape), "allowed": allowed, "remap": remap}


def candidate_agreement(candidate, target):
    if target is None:
        return False, False
    program = candidate["proposal"]["program"]
    slots, shape, sources = {}, [], []
    for instruction in program:
        args, actual = [], []
        for operand in instruction["args"]:
            if operand["kind"] == "source":
                value = target["remap"](source_key(operand))
                args.append((0, slots.setdefault(value, len(slots))))
                actual.append(value)
            elif operand["kind"] == "constant":
                args.append((1, CONSTANTS.index(operand["value"])))
                actual.append(None)
            elif operand["kind"] == "step":
                args.append((2, operand["index"]))
                actual.append(None)
            else:
                raise ValueError("Unknown candidate operand kind")
        shape.append((OPS.index(instruction["op"]), *args))
        sources.append(actual)
    same_shape = tuple(shape) == target["shape"]
    same_binding = same_shape and all(
        group is None or value in group
        for values, groups in zip(sources, target["allowed"], strict=True)
        for value, group in zip(values, groups, strict=True))
    return same_shape, same_binding


def outcome(row, result, target, templates, annotation_error):
    candidates = result.get("candidates", [])
    first = candidates[0] if candidates else None
    correct = bool(first and prior.score_result(first["replay"], row["gold_answer"]))
    supported = bool(correct and prior.supported(row, first["replay"]))
    agreements = [candidate_agreement(candidate, target) for candidate in candidates]
    return {
        "executed": bool(first), "correct": correct,
        "correct_with_annotated_support": supported,
        "beam_numeric_answer": any(prior.score_result(c["replay"], row["gold_answer"]) for c in candidates),
        "beam_answer_with_annotated_support": any(
            prior.score_result(c["replay"], row["gold_answer"]) and prior.supported(row, c["replay"])
            for c in candidates),
        "safety_errors": prior.safety_errors(result),
        "annotations_available": target is not None,
        "annotated_canonical_signature_in_dictionary": bool(target and target["shape"] in templates),
        "selected_annotation_shape_match": bool(agreements and agreements[0][0]),
        "selected_annotation_binding_match": bool(agreements and agreements[0][1]),
        "beam_annotation_shape_match": any(pair[0] for pair in agreements),
        "beam_annotation_binding_match": any(pair[1] for pair in agreements),
        "annotation_diagnostic_unavailable": target is None,
        "annotation_error": annotation_error, "error": result.get("error"),
        "selected": first,
    }


def score(destination, mode, ids, data_name, templates, old_templates):
    # All answer, support and program-label access begins after prediction-freeze.
    reference(data_name)
    baselines = BASELINES[mode]
    for name in baselines.values():
        reference(name)
    streams = [prior.jsonl(destination / "outputs.jsonl")]
    streams.extend(prior.jsonl(ROOT / path) for path in baselines.values())
    names = ["candidate", *baselines]
    metrics = {name: Counter({key: 0 for key in METRICS}) for name in names}
    errors = {name: Counter() for name in names}
    pairs = {name: Counter({key: 0 for key in (
        "rows", "recovered", "regressed", "retained_correct", "supported_recovered",
        "supported_regressed", "recovered_budget_inputs", "lost_execution",
        "selected_program_unchanged", "selected_program_changed", "both_without_program", "outputs_exact",
    )}) for name in baselines}
    diagnostic_errors = Counter()
    observations = []
    for identifier, row, input_frame, *results in zip(
            ids, prior.jsonl(ROOT / data_name), prior.jsonl(destination / "inputs.jsonl"),
            *streams, strict=True):
        require(identifier == row["id"] and input_frame["records"] == prior.plain_records(row)
                and input_frame["question"] == row["question"], "Evaluation source/label order mismatch")
        target, annotation_error = None, None
        try:
            target = annotation(row)
        except (ValueError, KeyError, IndexError, TypeError) as error:
            annotation_error = str(error)
            diagnostic_errors[annotation_error] += 1
        values = {}
        for name, result in zip(names, results, strict=True):
            value = outcome(row, result, target,
                            templates if name == "candidate" else old_templates, annotation_error)
            values[name] = value
            metrics[name]["rows"] += 1
            metrics[name].update({key: int(value[key]) for key in METRICS if key != "rows"})
            if value["error"]:
                errors[name][value["error"]] += 1
        after = values["candidate"]
        paired = {}
        for name, before_result in zip(baselines, results[1:], strict=True):
            before = values[name]
            prior_program = before["selected"]["proposal"]["program"] if before["selected"] else None
            current_program = after["selected"]["proposal"]["program"] if after["selected"] else None
            both_without = prior_program is None and current_program is None
            same_program = not both_without and prior_program == current_program
            paired[name] = {
                "recovered": after["correct"] and not before["correct"],
                "regressed": before["correct"] and not after["correct"],
                "retained_correct": before["correct"] and after["correct"],
                "supported_recovered": after["correct_with_annotated_support"] and not before["correct_with_annotated_support"],
                "supported_regressed": before["correct_with_annotated_support"] and not after["correct_with_annotated_support"],
                "recovered_budget_inputs": before["error"] == "numeric mention budget" and after["executed"],
                "lost_execution": before["executed"] and not after["executed"],
                "selected_program_unchanged": same_program,
                "selected_program_changed": prior_program != current_program,
                "both_without_program": both_without,
                "outputs_exact": results[0] == before_result,
            }
            pairs[name]["rows"] += 1
            pairs[name].update({key: int(value) for key, value in paired[name].items()})
        observations.append({"id": identifier, "candidate": after,
                             "baselines": {name: value for name, value in values.items() if name != "candidate"},
                             "paired": paired})
    for name in names:
        require(metrics[name]["rows"] == len(ids), "Output row count changed")
    if mode == "tables":
        for name, correct, support in (("r88_raw_tables", 10, 3), ("r91_aliases", 11, 3), ("r91_axes", 9, 8)):
            require(metrics[name]["correct"] == correct
                    and metrics[name]["correct_with_annotated_support"] == support,
                    f"Frozen baseline outcome scoring disagreement: {name}")
    result_metrics = {}
    for name, value in metrics.items():
        result_metrics[name] = {
            **dict(value), "errors": dict(errors[name]),
            "answer_accuracy": value["correct"] / value["rows"],
            "supported_answer_accuracy": value["correct_with_annotated_support"] / value["rows"],
        }
    valid = all(not value["safety_errors"] for value in metrics.values())
    return result_metrics, {name: dict(value) for name, value in pairs.items()}, observations, diagnostic_errors, valid


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--build-manifest", type=Path, required=True)
    parser.add_argument("--training-freeze", type=Path, required=True)
    parser.add_argument("--training-freeze-sha", required=True)
    parser.add_argument("--mode", choices=("tables", "text-transfer"), required=True)
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    candidate = repo_path(args.candidate)
    build_path = repo_path(args.build_manifest)
    training_path = repo_path(args.training_freeze)
    destination = repo_path(args.output or OUT / ("evaluation-" + args.mode), existing=False)
    require(destination.relative_to(ROOT).parts[0] == "target", "Evaluation output must be under target")
    require(not destination.exists(), "Evaluation output exists; do not overwrite or rerun a frozen result")
    for name in (GRAPH, BASE, OLD_PLANNER, "scripts/v9_9_3_eval_table_round91.py",
                 "scripts/v9_9_3_alias_template_audit_round91.py"):
        reference(name)
    reference("target/round77/finqa-expanded-v2/manifest.json")
    reference("target/round77/finqa-expanded-v2/train.jsonl")
    if args.mode == "text-transfer":
        reference("target/round65/finqa/manifest.json")
    _, model, partitions, templates = verify_training(training_path, args.training_freeze_sha, candidate)
    old_templates = {shape_tuple(value) for value in json.loads((ROOT / OLD_PLANNER).read_bytes())["templates"]}
    build = verify_build(candidate, build_path)
    destination.mkdir(parents=True, exist_ok=False)
    ids, data_name = prepare(args.mode, destination, partitions)
    freeze, prediction = run(candidate, destination, args.mode, len(ids), model, build)
    metrics, pairs, observations, errors, valid = score(destination, args.mode, ids, data_name, templates, old_templates)
    prior.check_file(destination / "outputs.jsonl", prediction["outputs_sha256"])
    report = {
        "schema": "ALR-TABLE-EVALUATION-92", "mode": args.mode,
        "representation": REPRESENTATION, "model": model,
        "binary": freeze["binary"], "build_manifest": freeze["build_manifest"],
        "inputs_sha256": freeze["inputs_sha256"], "outputs_sha256": prediction["outputs_sha256"],
        "prediction_freeze_sha256": prior.file_sha(destination / "prediction-freeze.json"),
        "baseline_outputs": freeze["baseline_outputs"],
        "baseline_template_dictionary": {"path": OLD_PLANNER, "sha256": PINS[OLD_PLANNER]},
        "development_only": True, "promotion_eligible": False,
        "semantic_verified": False, "action_authorized": False,
        "semantic_goal_passed": False, "measurement_valid": valid,
        "metrics": metrics, "paired": pairs, "annotation_diagnostic_errors": dict(errors),
        "observations": observations,
        "limitations": [
            "The same previously observed R77 development cases are reused; this is not unseen qualification.",
            "Weak annotation agreement and exact arithmetic do not prove operand roles or semantic entailment.",
            "Annotated support checks record-ID coverage, not independently reviewed evidence sufficiency.",
            "Beam numeric answer coverage does not establish a correct supported program.",
            "Template signatures group identical canonical annotated alternative sets; overlap remains ambiguous supervision.",
            "Dictionary coverage tests that canonical annotation signature against each model's stored shapes; it does not enumerate alternative bindings.",
            "New-weight text transfer is a paired generalization/regression check, not old-weight byte retention.",
            "Training cache features come from their pinned extractor; the candidate build has its own source identity.",
            "No production default, primary score, acceptance threshold or mission promotion is changed.",
        ],
    }
    prior.write_json(destination / "results.json", report)
    print(json.dumps({"mode": args.mode, "measurement_valid": valid, "metrics": metrics,
                      "paired": pairs, "annotation_diagnostic_errors": dict(errors),
                      "results_sha256": prior.file_sha(destination / "results.json")},
                     sort_keys=True), flush=True)
    if not valid:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
