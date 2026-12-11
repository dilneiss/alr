#!/usr/bin/env python3
"""Run R92 supervision checks, training and frozen native comparisons.

This coordinator keeps long jobs in one terminal, preserves every child log,
and stops on failure. It never overwrites a previous experiment or promotes a
candidate. Production code and dependency configuration are not changed here.
"""
from __future__ import annotations

import argparse
from contextlib import ExitStack
import json
import math
from pathlib import Path
import re
import subprocess
import sys
import time

from v9_9_3_eval_table_round91 import (ROOT, digest, encoded, file_sha, reject_gold,
                                       safety_errors, score_only_equal, verify_build_manifest,
                                       write_json)
from v9_9_3_owned_process_round92 import OwnedProcess


CACHE = ROOT / "target/round92/training-cache/manifest.json"
CACHE_SHA = "cc9a4dc3eb903d4a804ecb8e5e93d2f8d47938a60d07466951afa3fbb6a6efbd"
CANDIDATE = ROOT / "target/round92/build-92a/native-table.exe"
CANDIDATE_SHA = "b65f7cf2b9ea886e0d63448290012307e04fe2053600ede70542ee1e711b3126"
BUILD = ROOT / "target/round92/build-92a/build.json"
BUILD_SHA = "0fd21c8d050b02c6edea7ed6fe946de2c0b3ae430abd454565e4dce5173e11cc"
TEST_SOURCES = ("test_table_training_round92.py", "test_table_coordinator_round92.py")
EXPECTED_EVALUATIONS = {
    "tables": (1442, frozenset(("r88_raw_tables", "r91_aliases", "r91_axes"))),
    "text-transfer": (430, frozenset(("r88_raw_text",))),
    "legacy-raw-retention": (430, frozenset()),
}
EXPECTED_BASELINE_OUTPUTS = {
    "tables": {
        "r88_raw_tables": ("target/round88/native-tables/outputs.jsonl",
                           "e3262341a91eb6c16c66460e5f2161b9ba784a9d74fbbdc3ecf6797f4dc65fb2"),
        "r91_aliases": ("target/round91/aliases/outputs.jsonl",
                        "f7054af0625c9eaf86721255454f9a0c5849c061175bfed19abfb3d0970746b9"),
        "r91_axes": ("target/round91/axes/outputs.jsonl",
                     "800ea72f6d7c788d657588a391a139a5ec04cd15a8becd9c5de78d367880836d"),
    },
    "text-transfer": {
        "r88_raw_text": ("target/round88/native-raw/outputs.jsonl",
                         "e10b6e6ad02af488c39ee7e255a3bd9da54ec288821f1151dcd214e1f4c64c9e"),
    },
}
EXPECTED_LEGACY_RETENTION = (
    "target/round88/native-raw/outputs.jsonl",
    "e10b6e6ad02af488c39ee7e255a3bd9da54ec288821f1151dcd214e1f4c64c9e",
)
EXPECTED_LEGACY_INPUT = (
    "target/round88/native-raw/inputs.jsonl",
    "af64d50e0b1366662db15326d6411d24e6e128201799786522d825b8f76849ab",
)
EXPECTED_INPUT_PROVENANCE = {
    "tables": {
        "source_data": {
            "path": "target/round77/finqa-expanded-v2/dev-tables.jsonl",
            "sha256": "7bcef14045d1ea31cde830b7ff5084fbc5f40902ebed5aa78b9aa16f5efecd0e",
        },
        "frozen_input_source": {
            "path": "target/round91/axes/inputs.jsonl",
            "sha256": "cb6597a3af52d675f3df49edb40ab5bac5ba738c141503a5e9c226f865478df6",
        },
        "text_wrapper_change": None,
    },
    "text-transfer": {
        "source_data": {
            "path": "target/round65/finqa/dev-text.jsonl",
            "sha256": "cdc0f9fb43b7379e74d50156469e0efa5ea3d0ac750956061270f856dfd88fc4",
        },
        "frozen_input_source": {
            "path": "target/round88/native-raw/inputs.jsonl",
            "sha256": "af64d50e0b1366662db15326d6411d24e6e128201799786522d825b8f76849ab",
        },
        "text_wrapper_change": "raw_table, mode=axes, tables=[]",
    },
}


def validate_directories(output, training):
    """Reject overlapping experiment roots before creating any output."""
    output, training = output.resolve(), training.resolve()
    if output == training or output in training.parents or training in output.parents:
        raise ValueError("Coordinator and training directories must not overlap")
    target = (ROOT / "target").resolve()
    for path in (output, training):
        if target not in path.parents or path.exists():
            raise ValueError("Use new, exclusive repository target directories")


def source_hashes():
    paths = set((ROOT / "scripts").glob("v9_9_3_*.py"))
    paths.update(ROOT / "scripts" / name for name in TEST_SOURCES)
    return {path.relative_to(ROOT).as_posix(): file_sha(path) for path in sorted(paths)}


def require_sources(expected):
    actual = source_hashes()
    if actual != expected:
        changed = sorted(name for name in set(actual) | set(expected)
                         if actual.get(name) != expected.get(name))
        raise ValueError("Research sources changed after prerequisite freeze: " + ", ".join(changed))


def checked_count(value, label, maximum):
    if type(value) is not int or not 0 <= value <= maximum:
        raise ValueError("Invalid integer observation count: " + label)
    return value


def selected_program(outcome):
    selected = outcome.get("selected")
    if selected is None:
        return None
    if not isinstance(selected, dict):
        raise ValueError("Malformed selected native candidate")
    proposal = selected.get("proposal")
    if not isinstance(proposal, dict) or not isinstance(proposal.get("program"), list):
        raise ValueError("Malformed selected native program")
    return proposal["program"]


def validate_prediction_binding(result, legacy, directory):
    """Verify that the scored rows are bound to unchanged native I/O bytes."""
    freeze_path = directory / "freeze.json"
    prediction_path = directory / "prediction-freeze.json"
    inputs_path = directory / "inputs.jsonl"
    outputs_path = directory / "outputs.jsonl"
    freeze_bytes = freeze_path.read_bytes()
    prediction_bytes = prediction_path.read_bytes()
    freeze = json.loads(freeze_bytes)
    prediction = json.loads(prediction_bytes)
    freeze_hash = digest(freeze_bytes)
    prediction_hash = digest(prediction_bytes)
    input_hash, output_hash = file_sha(inputs_path), file_sha(outputs_path)
    expected_mode = "raw-retention" if legacy else result["mode"]
    expected_rows = (result["metrics"]["rows"] if legacy
                     else result["metrics"]["candidate"]["rows"])
    if (freeze.get("mode") != expected_mode
            or type(freeze.get("rows")) is not int
            or freeze["rows"] != expected_rows
            or freeze.get("inputs_sha256") != input_hash
            or prediction.get("inputs_sha256") != input_hash
            or prediction.get("outputs_sha256") != output_hash
            or result.get("inputs_sha256") != input_hash
            or result.get("outputs_sha256") != output_hash
            or type(prediction.get("return_code")) is not int
            or prediction["return_code"] != 0
            or prediction.get("gold_sent_to_executable") is not False
            or prediction.get("labels_scored") is not False):
        raise ValueError("Native prediction or scored I/O identity mismatch")
    if (freeze.get("development_only") is not True
            or freeze.get("promotion_eligible") is not False
            or freeze.get("inference_input_excludes_gold") is not True
            or freeze.get("primary_read") is not False
            or freeze.get("protected_final_read") is not False
            or freeze.get("official_validation_read") is not False
            or freeze.get("official_test_read") is not False
            or (not legacy and freeze.get("selected_model_fixed_before_development") is not True)):
        raise ValueError("Pre-inference development isolation contract mismatch")
    # Validate native frames and reject leaked labels before enforcing their
    # source lineage, so a gold-bearing input is diagnosed as such even if
    # its local hashes have been rebound.
    with inputs_path.open("rb") as input_stream, outputs_path.open("rb") as output_stream:
        input_rows = 0
        for index, raw in enumerate(input_stream):
            candidate_input = json.loads(raw)
            if not isinstance(candidate_input, dict):
                raise ValueError(f"Malformed frozen native input frame at row {index}")
            reject_gold(candidate_input)
            input_rows += 1
        counts = (input_rows, sum(1 for _ in output_stream))
    if counts != (expected_rows, expected_rows):
        raise ValueError("Frozen native input/output inventory has a different row count")
    if legacy:
        if (freeze.get("schema") != "ALR-TABLE-EVALUATION-FREEZE-1"
                or prediction.get("binary_sha256") != freeze.get("binary_sha256")
                or prediction.get("binary_sha256") != result.get("binary_sha256")):
            raise ValueError("Legacy prediction executable identity mismatch")
    else:
        inventory_path = directory / "inventory.json"
        if (not isinstance(freeze.get("inventory_sha256"), str)
                or freeze["inventory_sha256"] != file_sha(inventory_path)):
            raise ValueError("R92 input inventory changed after pre-inference freeze")
        inventory_bytes = inventory_path.read_bytes()
        if digest(inventory_bytes) != freeze["inventory_sha256"]:
            raise ValueError("R92 input inventory changed during frozen read")
        inventory = json.loads(inventory_bytes)
        expected_ids = [item["id"] for item in result["observations"]]
        if (not isinstance(inventory, dict)
                or inventory.get("ids") != expected_ids
                or len(expected_ids) != expected_rows
                or any(inventory.get(key) != value for key, value
                       in EXPECTED_INPUT_PROVENANCE[result["mode"]].items())
                or inventory.get("source_records_and_questions_unchanged") is not True
                or inventory.get("input_bytes_unchanged") is not (result["mode"] == "tables")):
            raise ValueError("R92 evaluated observation IDs differ from frozen input inventory")
        frozen_source = EXPECTED_INPUT_PROVENANCE[result["mode"]]["frozen_input_source"]
        source_path = ROOT / frozen_source["path"]
        source_hash = frozen_source["sha256"]
        frozen_data = EXPECTED_INPUT_PROVENANCE[result["mode"]]["source_data"]
        data_path = ROOT / frozen_data["path"]
        data_hash = frozen_data["sha256"]
        if file_sha(data_path) != data_hash:
            raise ValueError("R92 frozen source dataset bytes changed")
        # The evaluator derives inventory IDs in source-data order before
        # prediction. Independently derive that order here: a rebound
        # inventory/report pair must not reassign native rows to other cases.
        with data_path.open("rb") as dataset_stream:
            dataset_ids = []
            for index, raw in enumerate(dataset_stream):
                source_row = json.loads(raw)
                if (not isinstance(source_row, dict)
                        or not isinstance(source_row.get("id"), str)
                        or not source_row["id"]):
                    raise ValueError(f"R92 malformed frozen source ID at row {index}")
                dataset_ids.append(source_row["id"])
        if dataset_ids != expected_ids:
            raise ValueError("R92 observed case IDs differ from frozen source dataset order")
        if file_sha(source_path) != source_hash:
            raise ValueError("R92 frozen input source bytes changed")
        if result["mode"] == "tables":
            if input_hash != source_hash:
                raise ValueError("R92 table inputs differ from frozen axes bytes")
        else:
            # Only the declared raw -> raw_table axes wrapper is permitted.
            # Compare every field, not just the inventory's assertion.
            with source_path.open("rb") as source_stream, inputs_path.open("rb") as actual_stream:
                for index, (source_line, actual_line) in enumerate(
                        zip(source_stream, actual_stream, strict=True)):
                    source_frame = json.loads(source_line)
                    actual_frame = json.loads(actual_line)
                    if (not isinstance(source_frame, dict)
                            or not isinstance(actual_frame, dict)
                            or source_frame.get("kind") != "raw"
                            or not isinstance(source_frame.get("records"), list)
                            or not isinstance(source_frame.get("question"), str)
                            or actual_frame != {
                                "kind": "raw_table", "mode": "axes", "tables": [],
                                "records": source_frame.get("records"),
                                "question": source_frame.get("question"),
                            }):
                        raise ValueError(
                            f"R92 text-transfer input differs from frozen wrapper at row {index}")
        if file_sha(source_path) != source_hash:
            raise ValueError("R92 frozen input source changed during reconciliation")
        model = freeze.get("model")
        planner = model.get("planner") if isinstance(model, dict) else None
        training_freeze = model.get("training_freeze") if isinstance(model, dict) else None
        if (not isinstance(model, dict) or not isinstance(planner, dict)
                or not isinstance(training_freeze, dict)
                or not isinstance(planner.get("sha256"), str) or not planner["sha256"]
                or not isinstance(training_freeze.get("sha256"), str)
                or not training_freeze["sha256"]
                or result.get("model") != model
                or result.get("build_manifest") != freeze.get("build_manifest")
                or result.get("baseline_outputs") != freeze.get("baseline_outputs")
                or result.get("representation") != freeze.get("representation")):
            raise ValueError("R92 reported model, build, or baselines differ from inference freeze")
        if (freeze.get("schema") != "ALR-TABLE-EVALUATION-FREEZE-92"
                or result.get("prediction_freeze_sha256") != file_sha(prediction_path)
                or not isinstance(freeze.get("binary"), dict)
                or prediction.get("binary_sha256") != freeze["binary"].get("sha256")
                or result.get("binary") != freeze["binary"]
                or prediction.get("planner_sha256") != planner["sha256"]
                or prediction.get("training_freeze_sha256")
                != training_freeze["sha256"]):
            raise ValueError("R92 prediction model or executable identity mismatch")
        baseline_spec = EXPECTED_BASELINE_OUTPUTS[result["mode"]]
        expected_baselines = {path: sha for path, sha in baseline_spec.values()}
        if freeze.get("baseline_outputs") != expected_baselines:
            raise ValueError("R92 baseline identities differ from pinned comparison files")
        for path, sha in baseline_spec.values():
            if file_sha(ROOT / path) != sha:
                raise ValueError("R92 frozen baseline output bytes changed: " + path)
    if legacy:
        input_reference, input_reference_sha = EXPECTED_LEGACY_INPUT
        if input_hash != input_reference_sha or file_sha(ROOT / input_reference) != input_reference_sha:
            raise ValueError("Legacy raw-retention inputs differ from pinned R88 bytes")
        legacy_path, legacy_hash = EXPECTED_LEGACY_RETENTION
        reference_path = ROOT / legacy_path
        if file_sha(reference_path) != legacy_hash:
            raise ValueError("Legacy R88 retention baseline identity mismatch")
        with outputs_path.open("rb") as stream, reference_path.open("rb") as reference:
            max_error = 0.0
            for index, (raw, original, observation) in enumerate(
                    zip(stream, reference, result["observations"], strict=True)):
                native = json.loads(raw)
                prior = json.loads(original)
                if not isinstance(native, dict) or not isinstance(prior, dict):
                    raise ValueError(f"Malformed legacy native output frame at row {index}")
                if observation["safety_errors"] != safety_errors(native):
                    raise ValueError(
                        f"Scored legacy safety differs from frozen native output at row {index}")
                retained, score_error = score_only_equal(prior, native)
                max_error = max(max_error, score_error)
                if (observation.get("exact") is not (prior == native)
                        or observation.get("retained") is not retained
                        or type(observation.get("max_proposal_score_error")) not in (int, float)
                        or not math.isfinite(observation["max_proposal_score_error"])
                        or abs(observation["max_proposal_score_error"] - score_error) > 1e-12):
                    raise ValueError(
                        f"Legacy reported retention differs from frozen R88 output at row {index}")
            metrics = result["metrics"]
            if (metrics.get("score_tolerance") != 1e-5
                    or type(metrics.get("max_proposal_score_error")) not in (int, float)
                    or not math.isfinite(metrics["max_proposal_score_error"])
                    or abs(metrics["max_proposal_score_error"] - max_error) > 1e-12):
                raise ValueError("Legacy retention error summary differs from frozen R88 output")
        if file_sha(reference_path) != legacy_hash:
            raise ValueError("Legacy R88 retention baseline changed during reconciliation")
        if file_sha(ROOT / input_reference) != input_reference_sha:
            raise ValueError("Legacy R88 input baseline changed during reconciliation")
    if not legacy:
        with ExitStack() as stack:
            stream = stack.enter_context(outputs_path.open("r", encoding="utf-8"))
            baselines = {name: stack.enter_context((ROOT / path).open("r", encoding="utf-8"))
                         for name, (path, _) in baseline_spec.items()}
            for index, frames in enumerate(zip(
                    stream, result["observations"], *baselines.values(), strict=True)):
                raw, observation, *baseline_raws = frames
                native = json.loads(raw)
                if not isinstance(native, dict):
                    raise ValueError(f"Malformed native output frame at row {index}")
                candidates = native.get("candidates", [])
                if not isinstance(candidates, list):
                    raise ValueError(f"Malformed native candidate list at row {index}")
                selected = candidates[0] if candidates else None
                recorded = observation["candidate"]
                if (recorded.get("selected") != selected
                        or recorded.get("error") != native.get("error")):
                    raise ValueError(
                        f"Scored candidate does not match frozen native output at row {index}")
                if recorded.get("safety_errors") != safety_errors(native):
                    raise ValueError(
                        f"Scored candidate safety differs from frozen native output at row {index}")
                for (name, _), baseline_raw in zip(baselines.items(), baseline_raws, strict=True):
                    baseline = json.loads(baseline_raw)
                    if not isinstance(baseline, dict):
                        raise ValueError(f"Malformed baseline output at row {index}: {name}")
                    candidates = baseline.get("candidates", [])
                    if not isinstance(candidates, list):
                        raise ValueError(f"Malformed baseline candidates at row {index}: {name}")
                    observed = observation["baselines"][name]
                    if (observed.get("selected") != (candidates[0] if candidates else None)
                            or observed.get("error") != baseline.get("error")
                            or observation["paired"][name]["outputs_exact"] != (native == baseline)):
                        raise ValueError(
                            f"Scored baseline does not match frozen output at row {index}: {name}")
                    if observed.get("safety_errors") != safety_errors(baseline):
                        raise ValueError(
                            f"Scored baseline safety differs from frozen output at row {index}: {name}")
        # The first digest alone does not prevent a baseline being replaced
        # between hash and JSONL read.
        for path, sha in baseline_spec.values():
            if file_sha(ROOT / path) != sha:
                raise ValueError("Baseline output bytes changed during scored reconciliation: " + path)
    # Apply the final native byte-identity barrier to legacy retention too,
    # after all JSONL decoding and per-frame safety reconciliation.
    if file_sha(inputs_path) != input_hash or file_sha(outputs_path) != output_hash:
        raise ValueError("Native input/output bytes changed during scored reconciliation")
    if file_sha(freeze_path) != freeze_hash or file_sha(prediction_path) != prediction_hash:
        raise ValueError("Native prediction/freeze metadata changed during reconciliation")
    if not legacy and file_sha(inventory_path) != freeze["inventory_sha256"]:
        raise ValueError("R92 input inventory changed during scored reconciliation")
    if not legacy and (file_sha(source_path) != source_hash
                       or file_sha(data_path) != data_hash):
        raise ValueError("R92 frozen input provenance changed during scored reconciliation")


def validate_observations(result, legacy):
    """Reconcile the published aggregate against every frozen per-case observation."""
    observations = result.get("observations")
    if not isinstance(observations, list) or not observations:
        raise ValueError("Missing nonempty frozen observation inventory")
    rows = len(observations)
    metrics = result["metrics"]
    if legacy:
        if metrics["rows"] != rows:
            raise ValueError("Legacy observation count differs from summary")
        # Legacy native I/O is reconciled in positional order. The reported
        # index must identify that exact row, not merely exist as decoration.
        for index, observation in enumerate(observations):
            if (not isinstance(observation, dict)
                    or type(observation.get("index")) is not int
                    or observation["index"] != index):
                raise ValueError("Legacy observation index differs from frozen row order")
        for key in ("retained", "exact", "safety_errors"):
            total = 0
            for observation in observations:
                if not isinstance(observation, dict):
                    raise ValueError("Malformed legacy observation")
                value = observation.get(key)
                if key == "safety_errors":
                    value = checked_count(value, key, rows)
                elif type(value) is bool:
                    value = int(value)
                else:
                    raise ValueError("Malformed legacy boolean observation: " + key)
                total += value
            if total != metrics.get(key):
                raise ValueError("Legacy observations disagree with summary: " + key)
        if (metrics.get("exact", -1) > metrics["retained"]
                or metrics["retained"] != rows):
            raise ValueError("Legacy byte-exact retention exceeds or contradicts retained cases")
        return

    paired = result.get("paired")
    if not isinstance(paired, dict) or not paired:
        raise ValueError("Missing paired observation inventory")
    expected_names = set(metrics) - {"candidate"}
    if set(paired) != expected_names:
        raise ValueError("The paired inventories differ from the baseline inventories")
    for name, counts in metrics.items():
        if not isinstance(counts, dict) or counts.get("rows") != rows:
            raise ValueError("Metric row inventory disagrees with observations: " + name)
    for name, counts in paired.items():
        if not isinstance(counts, dict) or counts.get("rows") != rows:
            raise ValueError("Paired row inventory disagrees with observations: " + name)
    ids = set()
    metrics_sums = {name: {} for name in metrics}
    errors_sums = {name: {} for name in metrics}
    paired_sums = {name: {} for name in paired}
    annotation_errors = {}
    for observation in observations:
        if not isinstance(observation, dict) or not isinstance(observation.get("id"), str):
            raise ValueError("Malformed or missing observation identifier")
        identifier = observation["id"]
        if not identifier or identifier in ids:
            raise ValueError("Duplicated or empty observation identifier")
        ids.add(identifier)
        values = {"candidate": observation.get("candidate")}
        baselines = observation.get("baselines")
        comparisons = observation.get("paired")
        if (not isinstance(baselines, dict) or set(baselines) != expected_names
                or not isinstance(comparisons, dict) or set(comparisons) != expected_names):
            raise ValueError("Observation baseline identities differ from summary")
        values.update(baselines)
        diagnostic = values["candidate"].get("annotation_error") if isinstance(values["candidate"], dict) else None
        if diagnostic is not None:
            if not isinstance(diagnostic, str) or not diagnostic:
                raise ValueError("Malformed annotation diagnostic label")
            annotation_errors[diagnostic] = annotation_errors.get(diagnostic, 0) + 1
        for name, value in values.items():
            if not isinstance(value, dict):
                raise ValueError("Malformed candidate or baseline observation")
            error = value.get("error")
            if error is not None:
                if not isinstance(error, str) or not error:
                    raise ValueError("Malformed error label in observation")
                errors_sums[name][error] = errors_sums[name].get(error, 0) + 1
            if value.get("annotation_error") != diagnostic:
                raise ValueError("Annotation diagnostic differs across frozen baselines")
            if value.get("executed") is not (value.get("selected") is not None):
                raise ValueError("Execution flag contradicts selected native candidate")
            for key in ("correct", "correct_with_annotated_support", "executed",
                        "beam_numeric_answer", "beam_answer_with_annotated_support",
                        "annotations_available", "annotated_canonical_signature_in_dictionary",
                        "selected_annotation_shape_match", "selected_annotation_binding_match",
                        "beam_annotation_shape_match", "beam_annotation_binding_match",
                        "annotation_diagnostic_unavailable"):
                if type(value.get(key)) is not bool:
                    raise ValueError("Malformed boolean observation: " + key)
                metrics_sums[name][key] = metrics_sums[name].get(key, 0) + int(value[key])
            safety = checked_count(value.get("safety_errors"), "safety_errors", rows)
            metrics_sums[name]["safety_errors"] = metrics_sums[name].get("safety_errors", 0) + safety
            if (value["correct_with_annotated_support"] and not value["correct"]
                    or value["correct"] and not value["executed"]
                    or value["correct"] and not value["beam_numeric_answer"]
                    or value["correct_with_annotated_support"]
                    and not value["beam_answer_with_annotated_support"]
                    or value["annotation_diagnostic_unavailable"] == value["annotations_available"]
                    or value["annotated_canonical_signature_in_dictionary"]
                    and not value["annotations_available"]
                    or value["selected_annotation_shape_match"]
                    and not value["annotations_available"]
                    or value["beam_annotation_shape_match"]
                    and not value["annotations_available"]
                    or value["selected_annotation_binding_match"]
                    and not value["selected_annotation_shape_match"]
                    or value["selected_annotation_shape_match"]
                    and not value["beam_annotation_shape_match"]
                    or value["selected_annotation_binding_match"]
                    and not value["beam_annotation_binding_match"]
                    or value["beam_annotation_binding_match"]
                    and not value["beam_annotation_shape_match"]):
                raise ValueError("Observation contains logically impossible dependent metrics")
        for name, value in comparisons.items():
            if not isinstance(value, dict):
                raise ValueError("Malformed paired observation")
            for key in ("recovered", "regressed", "retained_correct", "supported_recovered",
                        "supported_regressed", "recovered_budget_inputs", "lost_execution",
                        "selected_program_unchanged", "selected_program_changed",
                        "both_without_program", "outputs_exact"):
                if type(value.get(key)) is not bool:
                    raise ValueError("Malformed paired boolean observation: " + key)
                paired_sums[name][key] = paired_sums[name].get(key, 0) + int(value[key])
            after, before = values["candidate"], values[name]
            current_program, prior_program = selected_program(after), selected_program(before)
            both_without = current_program is None and prior_program is None
            same_program = not both_without and current_program == prior_program
            if (value["recovered"] != (after["correct"] and not before["correct"])
                    or value["regressed"] != (before["correct"] and not after["correct"])
                    or value["retained_correct"] != (before["correct"] and after["correct"])
                    or value["supported_recovered"] != (
                        after["correct_with_annotated_support"]
                        and not before["correct_with_annotated_support"])
                    or value["supported_regressed"] != (
                        before["correct_with_annotated_support"]
                        and not after["correct_with_annotated_support"])
                    or value["lost_execution"] != (
                        before["executed"] and not after["executed"])
                    or value["recovered_budget_inputs"] != (
                        before.get("error") == "numeric mention budget" and after["executed"])
                    or value["both_without_program"] != both_without
                    or value["selected_program_unchanged"] != same_program
                    or value["selected_program_changed"] != (prior_program != current_program)):
                raise ValueError("Paired observations contradict their individual outcomes")
    for name, sums in metrics_sums.items():
        if any(metrics[name].get(key) != value for key, value in sums.items()):
            raise ValueError("Metric aggregate differs from frozen observations: " + name)
        counts = metrics[name]
        if counts.get("errors") != errors_sums[name]:
            raise ValueError("Error histogram differs from frozen observations: " + name)
        if sums["safety_errors"] != 0:
            raise ValueError("A baseline or candidate has unsafe observations: " + name)
        for field, numerator in (("answer_accuracy", sums["correct"]),
                                 ("supported_answer_accuracy",
                                  sums["correct_with_annotated_support"])):
            reported = counts.get(field)
            expected = numerator / rows
            if (type(reported) not in (int, float) or not math.isfinite(reported)
                    or abs(reported - expected) > 1e-12):
                raise ValueError("Reported accuracy disagrees with frozen observations: " + name)
    for name, sums in paired_sums.items():
        if any(paired[name].get(key) != value for key, value in sums.items()):
            raise ValueError("Paired aggregate differs from frozen observations: " + name)
    if result.get("annotation_diagnostic_errors") != annotation_errors:
        raise ValueError("Annotation diagnostic histogram differs from frozen observations")


def summarize_result(name, path):
    raw = path.read_bytes()
    result = json.loads(raw)
    legacy = name == "legacy-raw-retention"
    if name not in EXPECTED_EVALUATIONS:
        raise ValueError("Unknown native comparison")
    # Capture native byte identities before any semantic reconciliation.
    # Otherwise files replaced after validation but before summary hashing
    # could become a newly trusted final-publication reference.
    evidence_names = ["freeze.json", "prediction-freeze.json",
                      "inputs.jsonl", "outputs.jsonl"]
    if not legacy:
        evidence_names.append("inventory.json")
    native_evidence_sha = {
        filename: file_sha(path.parent / filename) for filename in evidence_names
    }
    expected_rows, expected_baselines = EXPECTED_EVALUATIONS[name]
    expected_schema = "ALR-TABLE-EVALUATION-1" if legacy else "ALR-TABLE-EVALUATION-92"
    expected_mode = "raw-retention" if legacy else name
    if (not isinstance(result, dict) or result.get("schema") != expected_schema
            or result.get("mode") != expected_mode or result.get("measurement_valid") is not True
            or not isinstance(result.get("metrics"), dict) or not result["metrics"]):
        raise ValueError("Native comparison result does not satisfy its declared contract")
    if result.get("promotion_eligible") is not False or result.get("development_only") is not True:
        raise ValueError("Development-only comparison cannot be promotion eligible")
    if result.get("semantic_verified") is not False or result.get("action_authorized") is not False:
        raise ValueError("Research comparison cannot authorize an action or claim semantic proof")
    if legacy:
        metrics = result["metrics"]
        if (type(metrics.get("rows")) is not int or metrics["rows"] != expected_rows
                or type(metrics.get("retained")) is not int
                or not 0 <= metrics["retained"] <= metrics["rows"]
                or metrics.get("safety_errors") != 0):
            raise ValueError("Legacy retention counts or safety flags are invalid")
    else:
        metrics = result["metrics"]
        candidate = metrics.get("candidate")
        paired = result.get("paired")
        if not isinstance(paired, dict) or not paired:
            raise ValueError("Native comparison omitted paired recovery evidence")
        if (set(paired) != expected_baselines
                or set(metrics) != expected_baselines | {"candidate"}):
            raise ValueError("Required frozen baselines are missing or unexpectedly replaced")
        if (not isinstance(candidate, dict)
                or type(candidate.get("rows")) is not int or candidate["rows"] != expected_rows
                or type(candidate.get("correct")) is not int
                or not 0 <= candidate["correct"] <= candidate["rows"]
                or candidate.get("safety_errors") != 0):
            raise ValueError("Candidate accuracy or safety counts are invalid")
        for baseline, counters in paired.items():
            if (baseline not in metrics or not isinstance(metrics[baseline], dict)
                    or not isinstance(counters, dict)
                    or counters.get("rows") != candidate["rows"]
                    or metrics[baseline].get("rows") != candidate["rows"]):
                raise ValueError("Paired comparison has inconsistent row inventory")
            for key in ("recovered", "regressed", "retained_correct"):
                value = counters.get(key)
                if type(value) is not int or not 0 <= value <= candidate["rows"]:
                    raise ValueError("Invalid paired recovery/regression count")
            if (counters["recovered"] + counters["retained_correct"] != candidate["correct"]
                    or counters["regressed"] + counters["retained_correct"] != metrics[baseline].get("correct")):
                raise ValueError("Paired recovery/regression counts contradict accuracy totals")
    validate_observations(result, legacy)
    validate_prediction_binding(result, legacy, path.parent)
    summary = {"path": path.relative_to(ROOT).as_posix(),
               "sha256": digest(raw), "metrics": result["metrics"]}
    # Preserve byte identity of native evidence as well as the scored report.
    # Re-parsing a freeze after a whitespace-only edit would otherwise pass.
    for filename, expected in native_evidence_sha.items():
        if file_sha(path.parent / filename) != expected:
            raise ValueError(f"Native evidence changed during summary: {filename}")
    # Check the scored report LAST: it can change while final native evidence
    # is being hashed, even after semantic validation has already completed.
    if file_sha(path) != digest(raw):
        raise ValueError("Native comparison results changed during validation")
    summary["native_evidence_sha256"] = native_evidence_sha
    if not legacy:
        paired = result.get("paired")
        if not isinstance(paired, dict) or not paired:
            raise ValueError("Native comparison omitted paired regression and recovery evidence")
        summary["paired"] = paired
    return summary


def require_identity(path, expected):
    if file_sha(path) != expected:
        raise ValueError(f"Coordinator artifact identity mismatch: {path.relative_to(ROOT)}")


def validated_native_override(candidate, candidate_sha, build, build_sha):
    """Require explicit content-addressed pins for any replacement executable.

    Never infer a matching SHA from the file being evaluated. Validate source
    compatibility before creating any run or training output directory.
    """
    items = (candidate, candidate_sha, build, build_sha)
    if all(item is None for item in items):
        return CANDIDATE, CANDIDATE_SHA, BUILD, BUILD_SHA
    if any(item is None for item in items):
        raise ValueError("Native override requires candidate, candidate SHA, build manifest and build SHA")
    target = (ROOT / "target").resolve()
    paths = []
    for raw, expected in ((candidate, candidate_sha), (build, build_sha)):
        path = (ROOT / raw).resolve()
        if target not in path.parents or not path.is_file():
            raise ValueError("Native override must reference existing target artifacts")
        if not isinstance(expected, str) or re.fullmatch("[0-9a-f]{64}", expected) is None:
            raise ValueError("Native override requires lowercase SHA-256 pins")
        require_identity(path, expected)
        paths.append(path)
    candidate_path, build_path = paths
    binding = verify_build_manifest(candidate_path, build_path)
    if binding["sha256"] != build_sha:
        raise ValueError("Native build manifest binding mismatch")
    return candidate_path, candidate_sha, build_path, build_sha


def verify_final_prerequisites(training_freeze, frozen_sha):
    """Recheck frozen training and prerequisite bytes before publication."""
    for path, expected in (
            (CACHE, CACHE_SHA), (CANDIDATE, CANDIDATE_SHA),
            (BUILD, BUILD_SHA), (training_freeze, frozen_sha)):
        require_identity(path, expected)


def verify_final_evaluation_sources():
    """Recheck all pinned evaluation inputs and baselines at publication."""
    pinned = {}
    for provenance in EXPECTED_INPUT_PROVENANCE.values():
        for key in ("source_data", "frozen_input_source"):
            item = provenance[key]
            if item["path"] in pinned and pinned[item["path"]] != item["sha256"]:
                raise ValueError("Conflicting frozen evaluation identity: " + item["path"])
            pinned[item["path"]] = item["sha256"]
    for baselines in EXPECTED_BASELINE_OUTPUTS.values():
        for path, expected in baselines.values():
            if path in pinned and pinned[path] != expected:
                raise ValueError("Conflicting frozen evaluation identity: " + path)
            pinned[path] = expected
    for path, expected in (EXPECTED_LEGACY_INPUT, EXPECTED_LEGACY_RETENTION):
        if path in pinned and pinned[path] != expected:
            raise ValueError("Conflicting frozen evaluation identity: " + path)
        pinned[path] = expected
    for path, expected in sorted(pinned.items()):
        if file_sha(ROOT / path) != expected:
            raise ValueError("Frozen evaluation source changed before publication: " + path)


def verify_published_report(path, report):
    """Bind final status to the exact canonical bytes written by this run."""
    expected = digest(encoded(report) + b"\n")
    if file_sha(path) != expected:
        raise ValueError("Coordinator global results changed after publication")
    return expected


def status(path, value):
    # This is explicitly a mutable progress checkpoint, not frozen evidence.
    pending = path.with_suffix(".pending")
    pending.write_text(json.dumps(value, sort_keys=True) + "\n", encoding="utf-8")
    pending.replace(path)


def checked_stage_name(name):
    """Keep all logs and run manifests inside their exclusive output root."""
    if type(name) is not str or re.fullmatch(r"[a-z][a-z0-9-]{0,63}", name) is None:
        raise ValueError("Invalid stage name: expected lowercase ASCII letters, digits or hyphens")
    return name


def verify_stage_artifacts(result, output):
    """Require collected stage evidence to remain byte-identical."""
    name = checked_stage_name(result["phase"])
    if file_sha(output / (name + ".log")) != result["log_sha256"]:
        raise ValueError(f"Native comparison log changed after collection: {name}")
    if file_sha(output / (name + "-run.json")) != digest(encoded(result) + b"\n"):
        raise ValueError(f"Native comparison run manifest changed after collection: {name}")


def verify_all_stage_artifacts(records, output):
    """Fail closed if any previously completed stage lost its frozen bytes."""
    for result in records:
        verify_stage_artifacts(result, output)


def verify_publication_source_identity(frozen_sources, source_freeze, source_freeze_sha):
    """Bind final publication to its original source and source-freeze bytes."""
    require_sources(frozen_sources)
    require_identity(source_freeze, source_freeze_sha)


def verify_summary_artifacts(summaries, output):
    """Recheck each report at its exact expected evaluation destination."""
    for name, summary in summaries.items():
        checked_stage_name(name)
        path = (ROOT / summary["path"]).resolve()
        expected_path = (output / name / "results.json").resolve()
        if (ROOT.resolve() not in expected_path.parents
                or path != expected_path or not path.is_file()):
            raise ValueError(f"Native comparison report path is invalid: {name}")
        if file_sha(path) != summary["sha256"]:
            raise ValueError(f"Native comparison report changed after summary: {name}")


def verify_final_native_evidence(summaries, output):
    """Reconcile native inference evidence again after all mode summaries."""
    verify_summary_artifacts(summaries, output)
    for name, original in summaries.items():
        report_path = output / name / "results.json"
        for filename, expected in original["native_evidence_sha256"].items():
            if file_sha(report_path.parent / filename) != expected:
                raise ValueError(
                    f"Native comparison evidence changed after summary: {name}/{filename}")
        if summarize_result(name, report_path) != original:
            raise ValueError(f"Native comparison evidence changed after summary: {name}")
    # A later mode's semantic reconciliation may take time and overlap an
    # external write to an earlier mode. Recheck every previously accepted
    # report and native artifact after ALL mode reconciliations finish.
    verify_summary_artifacts(summaries, output)
    for name, original in summaries.items():
        directory = output / name
        for filename, expected in original["native_evidence_sha256"].items():
            if file_sha(directory / filename) != expected:
                raise ValueError(
                    f"Native comparison evidence changed after final mode: {name}/{filename}")
    # A results.json file may also be replaced while the LAST native hashes
    # are read. Finish with report identities, not a native evidence digest.
    verify_summary_artifacts(summaries, output)


def verify_publication_native_identity(summaries, output):
    """Recheck frozen native and report bytes after slower publication gates."""
    verify_summary_artifacts(summaries, output)
    for name, original in summaries.items():
        checked_stage_name(name)
        directory = output / name
        for filename, expected in original["native_evidence_sha256"].items():
            if file_sha(directory / filename) != expected:
                raise ValueError(
                    f"Native comparison evidence changed before publication: {name}/{filename}")
    # Recheck reports after reading the native files, not only before.
    verify_summary_artifacts(summaries, output)


def run_one(command, output, name, frozen_sources):
    require_sources(frozen_sources)
    checked_stage_name(name)
    log = output / (name + ".log")
    start = time.monotonic()
    # Reserve the exclusive log before mutating mutable progress state.
    # A rerun that cannot claim its log must leave prior status untouched.
    stream = log.open("xb")
    try:
        with stream:
            status(output / "status.json", {"phase": name, "status": "running", "command": command})
            process = OwnedProcess(command, cwd=ROOT, stdout=stream, stderr=subprocess.STDOUT)
            try:
                while True:
                    try:
                        code = process.wait(timeout=30)
                        break
                    except subprocess.TimeoutExpired:
                        print(json.dumps({"phase": name, "status": "running",
                                          "elapsed_seconds": round(time.monotonic() - start, 1)}),
                              flush=True)
            finally:
                # The command may have exited while a native descendant is
                # alive. Stop the tree before freezing the log bytes.
                process.close()
    except BaseException as error:
        # Includes an exception from the log stream's __exit__ (flush/close),
        # not only subprocess startup, wait, and owned-tree cleanup.
        status(output / "status.json", {
            "phase": name, "status": "failed", "command": command,
            "error_type": type(error).__name__, "message": str(error),
            "log": log.relative_to(ROOT).as_posix(),
            "not_a_successful_measurement": True,
        })
        raise
    try:
        result = {"phase": name, "return_code": code, "elapsed_seconds": time.monotonic() - start,
                  "command": command, "log": log.relative_to(ROOT).as_posix(),
                  "log_sha256": file_sha(log)}
        write_json(output / (name + "-run.json"), result)
    except BaseException as error:
        status(output / "status.json", {
            "phase": name, "status": "failed", "command": command,
            "return_code": code, "log": log.relative_to(ROOT).as_posix(),
            "not_a_successful_measurement": True,
            "error_type": type(error).__name__, "message": str(error),
        })
        raise
    try:
        require_sources(frozen_sources)
        verify_stage_artifacts(result, output)
    except BaseException as error:
        status(output / "status.json", {
            **result, "status": "failed", "not_a_successful_measurement": True,
            "error_type": type(error).__name__, "message": str(error),
        })
        raise
    status(output / "status.json", {
        **result, "status": "failed" if code else "completed",
        "not_a_successful_measurement": bool(code),
    })
    print(json.dumps(result), flush=True)
    if code:
        raise RuntimeError(f"{name} failed with exit {code}; original log retained")
    return result


def interrupted_log_identity(log):
    """Preserve the original stage failure even if a partial log is unreadable."""
    try:
        return {"log_sha256": file_sha(log)}
    except BaseException as error:
        # This is diagnostic evidence in an already interrupted batch.
        # Even cancellation/interrupt errors while hashing the partial
        # log must not replace the original process failure or prevent
        # the remaining stage identities and failure checkpoint.
        return {
            "log_sha256": None,
            "log_validation_error": f"{type(error).__name__}: {error}",
        }


def run_comparisons(jobs, output, frozen_sources):
    require_sources(frozen_sources)
    # Materialize once: an iterator/generator is otherwise consumed when
    # collecting names and silently launches no comparisons.
    jobs = list(jobs)
    if not jobs:
        raise ValueError("At least one native comparison is required")
    names = [name for name, _ in jobs]
    for name in names:
        checked_stage_name(name)
    if len(names) != len(set(names)):
        raise ValueError("Comparison names must be unique before launching processes")
    # A failed batch must be able to write its immutable interruption record.
    # Reject stale evidence before launching children rather than discovering
    # the collision while handling an unrelated process failure.
    interruption_path = output / "comparison-interruptions.json"
    if interruption_path.exists():
        raise FileExistsError(
            f"Native comparison interruption artifact already exists: {interruption_path}")
    # Fail before starting any child when a later stage already owns its log
    # or immutable result. The exclusive log open below remains authoritative
    # if a competing writer appears after this preflight.
    for name in names:
        for artifact in (output / (name + ".log"), output / (name + "-run.json")):
            if artifact.exists():
                raise FileExistsError(f"Native comparison artifact already exists: {artifact}")
    running = []
    startup_failures = []
    startup_cleanup_errors = []
    results = []
    completed = set()
    failed = True
    try:
        for name, command in jobs:
            require_sources(frozen_sources)
            log = output / (name + ".log")
            try:
                stream = log.open("xb")
            except BaseException as error:
                # Record this attempted stage even when no log handle could
                # be acquired. Earlier comparisons still need owned cleanup.
                startup_failures.append({
                    "phase": name, "command": command,
                    "log": log.relative_to(ROOT).as_posix(),
                    "log_sha256": None,
                    "log_validation_error": f"{type(error).__name__}: {error}",
                    "status": "startup_failed",
                    "return_code": None, "completed_run": False,
                })
                raise
            try:
                process = OwnedProcess(command, cwd=ROOT, stdout=stream, stderr=subprocess.STDOUT)
            except BaseException:
                log_close_error = None
                try:
                    stream.close()
                except BaseException as error:
                    # Do not replace the original startup failure with an
                    # error closing its partial log. Record both and continue
                    # the outer cleanup of already-launched comparisons.
                    startup_cleanup_errors.append(error)
                    log_close_error = f"{type(error).__name__}: {error}"
                startup_failures.append({
                    "phase": name, "command": command,
                    "log": log.relative_to(ROOT).as_posix(),
                    **interrupted_log_identity(log),
                    **({"log_close_error": log_close_error} if log_close_error else {}),
                    "status": "startup_failed",
                    "return_code": None, "completed_run": False,
                })
                raise
            running.append((name, command, log, stream, process, time.monotonic()))
        status(output / "status.json", {"phase": "native_comparisons", "status": "running",
                                       "jobs": [name for name, _ in jobs]})
        pending = list(running)
        last_progress = time.monotonic()
        last_source_check = time.monotonic()
        while pending:
            if time.monotonic() - last_source_check >= 5:
                require_sources(frozen_sources)
                last_source_check = time.monotonic()
            for item in tuple(pending):
                name, command, log, stream, process, start = item
                code = process.poll()
                if code is None:
                    continue
                # The native command may have exited while a descendant is
                # still alive. Close ownership before hashing output bytes.
                process.close()
                stream.close()
                result = {"phase": name, "return_code": code,
                          "observed_seconds_until_collection": time.monotonic() - start,
                          "command": command, "log": log.relative_to(ROOT).as_posix(),
                          "log_sha256": file_sha(log)}
                write_json(output / (name + "-run.json"), result)
                results.append(result)
                completed.add(name)
                pending.remove(item)
                print(json.dumps(result), flush=True)
                require_sources(frozen_sources)
                if code != 0:
                    raise RuntimeError(
                        f"Native comparison {name} failed with exit {code}; "
                        "other comparisons cancelled and all logs retained")
            if pending:
                if time.monotonic() - last_progress >= 30:
                    print(json.dumps({"phase": "native_comparisons", "status": "running",
                                      "pending": [item[0] for item in pending]}), flush=True)
                    last_progress = time.monotonic()
                time.sleep(0.1)
        failed = False
    finally:
        # Capture the original failure before best-effort process cleanup.
        # Without this, the interruption inventory records only *which*
        # stages stopped and loses *why* the batch was interrupted.
        original_error = sys.exc_info()[1]
        cleanup_errors = list(startup_cleanup_errors)
        for _, _, _, stream, process, _ in running:
            try:
                process.close()
            except BaseException as error:
                cleanup_errors.append(error)
            finally:
                try:
                    is_closed = stream.closed
                    closed_state_known = True
                except BaseException as error:
                    # Even inspecting a broken stream can fail. Keep closing
                    # best-effort and continue with all remaining owners.
                    cleanup_errors.append(error)
                    is_closed = False
                    closed_state_known = False
                if not is_closed:
                    try:
                        stream.close()
                    except BaseException as error:
                        # A failing log close must not skip cleanup of later
                        # owned processes or suppress interruption evidence.
                        cleanup_errors.append(error)
                    else:
                        # A custom stream can return from close() without
                        # actually releasing its handle. Never certify the
                        # batch cleanup from an unverified close operation.
                        # If the initial closed property already failed, that
                        # failure was recorded and cannot be certified anyway.
                        if closed_state_known:
                            try:
                                if not stream.closed:
                                    cleanup_errors.append(RuntimeError(
                                        "Comparison log remained open after close"))
                            except BaseException as error:
                                cleanup_errors.append(error)
        if failed or cleanup_errors:
            cancelled = list(startup_failures)
            for name, command, log, stream, _, start in running:
                if name in completed:
                    continue
                cancelled.append({
                    "phase": name, "command": command,
                    "log": log.relative_to(ROOT).as_posix(),
                    **interrupted_log_identity(log),
                    "observed_seconds_until_cancellation": time.monotonic() - start,
                    "status": "interrupted_or_uncollected",
                    "return_code": None,
                    "completed_run": False,
                })
            interruption = {
                "schema": "ALR-TABLE-ROUND92-COMPARISON-INTERRUPTIONS-1",
                "completed": [name for name in names if name in completed],
                "interrupted_or_uncollected": cancelled,
                "cleanup_verified": not cleanup_errors,
                "not_a_successful_measurement": True,
            }
            if cleanup_errors:
                interruption["cleanup_errors"] = [
                    {"error_type": type(error).__name__, "message": str(error)}
                    for error in cleanup_errors
                ]
            if original_error is not None:
                interruption["error_type"] = type(original_error).__name__
                interruption["message"] = str(original_error)
            elif cleanup_errors:
                interruption["error_type"] = type(cleanup_errors[0]).__name__
                interruption["message"] = str(cleanup_errors[0])
            try:
                write_json(output / "comparison-interruptions.json", interruption)
            finally:
                # Preserve a usable mutable failure checkpoint even if a
                # competing writer claimed the immutable interruption path
                # after preflight. The original write error still propagates.
                status(output / "status.json", {
                    "phase": "native_comparisons", "status": "failed",
                    "completed": interruption["completed"],
                    "interrupted_or_uncollected": [item["phase"] for item in cancelled],
                    "cleanup_verified": interruption["cleanup_verified"],
                    "not_a_successful_measurement": True,
                    **({"cleanup_errors": interruption["cleanup_errors"]}
                       if cleanup_errors else {}),
                    **{key: interruption[key] for key in ("error_type", "message")
                       if key in interruption},
                })
        # When execution already failed, its original exception is the
        # primary error; the immutable manifest retains cleanup failures.
        if cleanup_errors and original_error is None:
            raise RuntimeError("Owned comparison process cleanup failed") from cleanup_errors[0]
    by_name = {item["phase"]: item for item in results}
    ordered = [by_name[name] for name in names]
    try:
        require_sources(frozen_sources)
        # Collection-time hashes alone do not ensure logs and immutable
        # per-stage manifests remain unchanged until batch acceptance.
        for result in ordered:
            verify_stage_artifacts(result, output)
    except BaseException as error:
        status(output / "status.json", {
            "phase": "native_comparisons", "status": "failed",
            "completed": names, "cleanup_verified": True,
            "not_a_successful_measurement": True,
            "error_type": type(error).__name__, "message": str(error),
        })
        raise
    status(output / "status.json", {
        "phase": "native_comparisons", "status": "completed",
        "completed": names, "cleanup_verified": True,
        "not_a_successful_measurement": False,
    })
    return ordered


def main():
    global CANDIDATE, CANDIDATE_SHA, BUILD, BUILD_SHA
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/round92/run-92a")
    parser.add_argument("--training-output", type=Path, default=ROOT / "target/round92/train-92a")
    parser.add_argument("--native-candidate", type=Path)
    parser.add_argument("--native-candidate-sha")
    parser.add_argument("--native-build-manifest", type=Path)
    parser.add_argument("--native-build-manifest-sha")
    args = parser.parse_args()
    output, training = args.output.resolve(), args.training_output.resolve()
    validate_directories(output, training)
    CANDIDATE, CANDIDATE_SHA, BUILD, BUILD_SHA = validated_native_override(
        args.native_candidate, args.native_candidate_sha,
        args.native_build_manifest, args.native_build_manifest_sha)
    for path, expected in ((CACHE, CACHE_SHA), (CANDIDATE, CANDIDATE_SHA), (BUILD, BUILD_SHA)):
        require_identity(path, expected)
    # The previous version checked only the old executable bytes here and
    # discovered stale source identities after expensive prerequisite tests.
    verify_build_manifest(CANDIDATE, BUILD)
    frozen_sources = source_hashes()
    coordinator_sha = frozen_sources["scripts/v9_9_3_run_table_round92.py"]
    output.mkdir(parents=True, exist_ok=False)
    source_freeze = output / "source-freeze.json"
    write_json(source_freeze, {"schema": "ALR-TABLE-ROUND92-SOURCE-FREEZE-1",
                              "source_hashes": frozen_sources,
                              "coordinator_sha256": coordinator_sha,
                              "frozen_before_prerequisite_tests": True})
    source_freeze_sha = file_sha(source_freeze)
    python = [sys.executable, "-B"]
    records = []
    try:
        records.append(run_one(python + ["scripts/test_table_coordinator_round92.py"],
                               output, "coordinator-tests", frozen_sources))
        records.append(run_one(python + ["scripts/test_table_training_round92.py"],
                               output, "supervision-tests", frozen_sources))
        records.append(run_one(python + [
            "scripts/v9_9_3_train_table_round92.py",
            "--cache-manifest", str(CACHE), "--cache-manifest-sha", CACHE_SHA,
            "--candidate", str(CANDIDATE), "--build-manifest", str(BUILD),
            "--output", str(training),
        ], output, "training", frozen_sources))
        freeze = training / "training-freeze.json"
        frozen_sha = file_sha(freeze)
        common = [
            "--candidate", str(CANDIDATE), "--build-manifest", str(BUILD),
            "--training-freeze", str(freeze), "--training-freeze-sha", frozen_sha,
        ]
        jobs = [(mode, python + ["scripts/v9_9_3_eval_table_round92.py", *common,
                                "--mode", mode, "--output", str(output / mode)])
                for mode in ("tables", "text-transfer")]
        jobs.append(("legacy-raw-retention", python + [
            "scripts/v9_9_3_eval_table_round91.py",
            "--candidate", str(CANDIDATE), "--build-manifest", str(BUILD),
            "--mode", "raw-retention", "--output", str(output / "legacy-raw-retention"),
        ]))
        records.extend(run_comparisons(jobs, output, frozen_sources))
        summaries = {}
        for name, _ in jobs:
            path = output / name / "results.json"
            summaries[name] = summarize_result(name, path)
        require_sources(frozen_sources)
        require_identity(source_freeze, source_freeze_sha)
        # Individual stages were checked at collection time. Revalidate all
        # immutable stage evidence before publishing the aggregate report so
        # earlier logs/manifests cannot change unnoticed during later stages.
        verify_all_stage_artifacts(records, output)
        verify_final_native_evidence(summaries, output)
        verify_final_prerequisites(freeze, frozen_sha)
        verify_final_evaluation_sources()
        # The preceding semantic and provenance gates can be lengthy. Recheck
        # all comparison identities as well as early stage logs/manifests.
        verify_all_stage_artifacts(records, output)
        verify_publication_native_identity(summaries, output)
        report = {
            "schema": "ALR-TABLE-ROUND92-RUN-1", "runs": records, "results": summaries,
            "native_candidate_path": CANDIDATE.relative_to(ROOT).as_posix(),
            "native_candidate_sha256": CANDIDATE_SHA,
            "native_build_sha256": BUILD_SHA,
            "training_freeze": freeze.relative_to(ROOT).as_posix(), "training_freeze_sha256": frozen_sha,
            "coordinator_sha256": coordinator_sha,
            "source_freeze": source_freeze.relative_to(ROOT).as_posix(),
            "source_freeze_sha256": source_freeze_sha,
            "promotion_eligible": False,
        }
        write_json(output / "results.json", report)
        # Do not publish a measured status if any stage changed while writing
        # the global report. The report may remain as non-accepted evidence.
        verify_all_stage_artifacts(records, output)
        verify_publication_native_identity(summaries, output)
        # Keep the trained model bound to the freeze recorded in the global
        # report even if it changed during report generation or source checks.
        verify_final_prerequisites(freeze, frozen_sha)
        # Likewise, no pinned source dataset or baseline may be replaced after
        # the earlier evaluation-source check and before measured publication.
        verify_final_evaluation_sources()
        verify_publication_source_identity(frozen_sources, source_freeze, source_freeze_sha)
        published_sha = verify_published_report(output / "results.json", report)
        status(output / "status.json", {"phase": "complete", "status": "measured",
                                       "results_sha256": published_sha})
        print(json.dumps(report), flush=True)
    except BaseException as error:
        status(output / "status.json", {
            "phase": "failed", "status": "failed",
            "not_a_successful_measurement": True,
            "error_type": type(error).__name__, "message": str(error),
            "completed_runs": records,
        })
        raise


if __name__ == "__main__":
    main()
