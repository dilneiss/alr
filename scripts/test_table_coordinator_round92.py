#!/usr/bin/env python3
"""Synthetic regression tests for the real R92 coordinator and process owner.

Only temporary source fixtures and short local Python processes are used.
No corpus, training cache, model, native candidate or external service is read.
The same suite exercises the platform branch on which it is actually run.
"""
from __future__ import annotations

from copy import deepcopy
from hashlib import sha256
from io import BytesIO, StringIO
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

import v9_9_3_run_table_round92 as coordinator
import v9_9_3_eval_table_round92 as evaluator

PRODUCTION_EVALUATIONS = dict(coordinator.EXPECTED_EVALUATIONS)
coordinator_production_baselines = deepcopy(coordinator.EXPECTED_BASELINE_OUTPUTS)
PRODUCTION_LEGACY_RETENTION = coordinator.EXPECTED_LEGACY_RETENTION
PRODUCTION_LEGACY_INPUT = coordinator.EXPECTED_LEGACY_INPUT

HEARTBEAT = r"""
from pathlib import Path
import sys
import time
path = Path(sys.argv[1])
print('descendant-started', flush=True)
deadline = time.monotonic() + 8
with path.open('ab', buffering=0) as stream:
    while time.monotonic() < deadline:
        stream.write((str(time.monotonic_ns()) + '\n').encode('ascii'))
        time.sleep(0.015)
"""

LEADER = r"""
import subprocess
import sys
import time
from pathlib import Path
child = subprocess.Popen([sys.executable, '-u', '-c', sys.argv[1], sys.argv[2]])
deadline = time.monotonic() + 3
while not Path(sys.argv[2]).exists() or not Path(sys.argv[2]).stat().st_size:
    if time.monotonic() >= deadline:
        raise RuntimeError('descendant did not start')
    time.sleep(0.005)
print('leader-started', flush=True)
if sys.argv[3] == 'wait':
    time.sleep(4)
"""


def python_command(source, *args):
    return [sys.executable, "-B", "-u", "-c", source, *(str(arg) for arg in args)]


def wait_for(predicate, message, timeout=2.5):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.005)
    raise AssertionError(message)


def heartbeat_value(path):
    try:
        value = path.read_bytes()
    except FileNotFoundError:
        return None
    return value or None


class SyntheticRepository(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="alr-r92-coordinator-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name) / "repo"
        (self.root / "scripts").mkdir(parents=True)
        self.sources = {
            "scripts/v9_9_3_a.py": b"# synthetic a\n",
            "scripts/v9_9_3_run_table_round92.py": b"# synthetic coordinator identity\n",
            "scripts/v9_9_3_z.py": b"# synthetic z\n",
            "scripts/test_table_training_round92.py": b"# synthetic supervision prerequisite\n",
            "scripts/test_table_coordinator_round92.py": b"# synthetic coordinator prerequisite\n",
        }
        for name, value in self.sources.items():
            (self.root / name).write_bytes(value)
        root_patch = patch.object(coordinator, "ROOT", self.root)
        root_patch.start()
        self.addCleanup(root_patch.stop)

    def output(self, name="run"):
        output = self.root / "target" / name
        output.mkdir(parents=True)
        return output

    def assert_heartbeat_active(self, path):
        wait_for(lambda: heartbeat_value(path) is not None, "Synthetic process did not create its heartbeat")
        previous = heartbeat_value(path)
        wait_for(lambda: (value := heartbeat_value(path)) is not None and value != previous,
                 "Synthetic process stopped before the cleanup assertion")

    def assert_heartbeat_stopped(self, path):
        previous = heartbeat_value(path)
        self.assertIsNotNone(previous)
        time.sleep(0.10)
        self.assertEqual(heartbeat_value(path), previous, "Owned descendant continued writing after close")

    def owned(self, command, log):
        stream = log.open("xb")
        self.addCleanup(stream.close)
        process = coordinator.OwnedProcess(command, cwd=self.root, stdout=stream,
                                           stderr=subprocess.STDOUT)
        self.addCleanup(process.close)
        return process

    def unrelated(self, marker):
        process = subprocess.Popen(python_command(HEARTBEAT, marker), cwd=self.root,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        def close():
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=2)

        self.addCleanup(close)
        return process


class DirectoryTests(SyntheticRepository):
    def test_native_rebuild_requires_explicit_sha_and_current_source_binding(self):
        output = self.output("native-rebuild")
        native = output / "native-table.exe"
        build = output / "build.json"
        native.write_bytes(b"synthetic compiled native program")
        build.write_bytes(b'{"schema":"synthetic"}\n')
        native_sha = sha256(native.read_bytes()).hexdigest()
        build_sha = sha256(build.read_bytes()).hexdigest()
        with patch.object(coordinator, "verify_build_manifest",
                          return_value={"sha256": build_sha}) as checked:
            result = coordinator.validated_native_override(
                native, native_sha, build, build_sha)
            self.assertEqual(result, (native, native_sha, build, build_sha))
            checked.assert_called_once_with(native, build)
        for values in (
                (native, None, build, build_sha),
                (native, "0" * 64, build, build_sha),
                (native, native_sha.upper(), build, build_sha),
                (self.root / "scripts" / "test_table_training_round92.py",
                 native_sha, build, build_sha)):
            with self.subTest(values=values):
                with self.assertRaises(ValueError):
                    coordinator.validated_native_override(*values)
        with patch.object(coordinator, "verify_build_manifest",
                          side_effect=ValueError("Frozen identity mismatch")):
            with self.assertRaisesRegex(ValueError, "Frozen identity mismatch"):
                coordinator.validated_native_override(
                    native, native_sha, build, build_sha)
        build.write_bytes(build.read_bytes() + b" ")
        with self.assertRaisesRegex(ValueError, "artifact identity mismatch"):
            coordinator.validated_native_override(native, native_sha, build, build_sha)

    def test_equal_and_ancestor_roots_are_rejected_before_mutation(self):
        base = self.root / "target" / "experiment"
        cases = ((base, base), (base, base / "tables"), (base / "nested", base))
        for output, training in cases:
            with self.subTest(output=output, training=training):
                with self.assertRaises(ValueError):
                    coordinator.validate_directories(output, training)
                self.assertFalse((self.root / "target").exists())

    def test_sibling_roots_are_valid_without_creating_them(self):
        output, training = (self.root / "target" / name for name in ("run", "training"))
        coordinator.validate_directories(output, training)
        self.assertFalse(output.exists())
        self.assertFalse(training.exists())

    def test_existing_or_non_target_output_is_rejected_without_touching_evidence(self):
        existing = self.output("existing")
        evidence = existing / "sentinel.bin"
        evidence.write_bytes(b"preserve original evidence\x00")
        other = self.root / "target" / "fresh"
        for bad in (existing, self.root / "scripts" / "target" / "outside",
                    self.root.parent / "target" / "outside", self.root / "target"):
            with self.subTest(path=bad):
                with self.assertRaises(ValueError):
                    coordinator.validate_directories(bad, other)
        self.assertEqual(evidence.read_bytes(), b"preserve original evidence\x00")
        self.assertFalse(other.exists())


class SourceIdentityTests(SyntheticRepository):
    def test_sources_include_prerequisites_in_sorted_byte_identified_inventory(self):
        (self.root / "scripts" / "unrelated.py").write_bytes(b"ignored\n")
        actual = coordinator.source_hashes()
        self.assertEqual(list(actual), sorted(self.sources))
        self.assertEqual(actual, {name: sha256(value).hexdigest() for name, value in self.sources.items()})
        coordinator.require_sources(actual)

    def test_modified_added_or_deleted_source_is_detected(self):
        expected = coordinator.source_hashes()
        path = self.root / "scripts/v9_9_3_a.py"
        original = path.read_bytes()
        path.write_bytes(original + b"# changed after prerequisite\n")
        with self.assertRaises(ValueError):
            coordinator.require_sources(expected)
        path.write_bytes(original)
        added = self.root / "scripts/v9_9_3_new.py"
        added.write_bytes(b"# newly introduced implementation\n")
        with self.assertRaises(ValueError):
            coordinator.require_sources(expected)
        added.unlink()
        path.unlink()
        with self.assertRaises(ValueError):
            coordinator.require_sources(expected)
        path.write_bytes(original)
        coordinator.require_sources(expected)

    def test_missing_named_test_prerequisite_fails_closed(self):
        (self.root / "scripts/test_table_training_round92.py").unlink()
        with self.assertRaises(FileNotFoundError):
            coordinator.source_hashes()

    def test_publication_rechecks_source_and_freeze_after_report_is_written(self):
        frozen_sources = coordinator.source_hashes()
        output = self.output("source-publication")
        source_freeze = output / "source-freeze.json"
        coordinator.write_json(source_freeze, {
            "schema": "synthetic-source-freeze", "source_hashes": frozen_sources,
        })
        source_freeze_sha = sha256(source_freeze.read_bytes()).hexdigest()
        coordinator.verify_publication_source_identity(
            frozen_sources, source_freeze, source_freeze_sha)
        source = self.root / "scripts/v9_9_3_a.py"
        original_source = source.read_bytes()
        try:
            source.write_bytes(original_source + b"# changed at publication\n")
            with self.assertRaisesRegex(ValueError, "Research sources changed"):
                coordinator.verify_publication_source_identity(
                    frozen_sources, source_freeze, source_freeze_sha)
        finally:
            source.write_bytes(original_source)
        original_freeze = source_freeze.read_bytes()
        try:
            source_freeze.write_bytes(original_freeze + b" ")
            with self.assertRaisesRegex(ValueError, "Coordinator artifact identity mismatch"):
                coordinator.verify_publication_source_identity(
                    frozen_sources, source_freeze, source_freeze_sha)
        finally:
            source_freeze.write_bytes(original_freeze)
        coordinator.verify_publication_source_identity(
            frozen_sources, source_freeze, source_freeze_sha)


class ResultSummaryTests(SyntheticRepository):
    def setUp(self):
        super().setUp()
        synthetic_contract = {
            "tables": (2, frozenset(("r88_raw_tables",))),
            "text-transfer": (2, frozenset(("r88_raw_tables",))),
            "legacy-raw-retention": (430, frozenset()),
        }
        contract_patch = patch.object(coordinator, "EXPECTED_EVALUATIONS", synthetic_contract)
        contract_patch.start()
        self.addCleanup(contract_patch.stop)
        baseline_path = self.root / "target/synthetic-baseline.jsonl"
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_bytes(
            b'{"action_authorized": false, "candidates": [], "error": null, '
            b'"semantic_verified": false}\n' * 2)
        self.baseline_sha = sha256(baseline_path.read_bytes()).hexdigest()
        baseline_patch = patch.object(coordinator, "EXPECTED_BASELINE_OUTPUTS", {
            "tables": {"r88_raw_tables": ("target/synthetic-baseline.jsonl", self.baseline_sha)},
            "text-transfer": {"r88_raw_tables": ("target/synthetic-baseline.jsonl", self.baseline_sha)},
        })
        baseline_patch.start()
        self.addCleanup(baseline_patch.stop)
        legacy_path = self.root / "target/synthetic-legacy-baseline.jsonl"
        legacy_path.write_bytes(
            b'{"action_authorized": false, "candidates": [], '
            b'"semantic_verified": false}\n' * 430)
        self.legacy_sha = sha256(legacy_path.read_bytes()).hexdigest()
        legacy_patch = patch.object(
            coordinator, "EXPECTED_LEGACY_RETENTION",
            ("target/synthetic-legacy-baseline.jsonl", self.legacy_sha))
        legacy_patch.start()
        self.addCleanup(legacy_patch.stop)
        legacy_inputs = self.root / "target/synthetic-legacy-inputs.jsonl"
        legacy_inputs.write_bytes(b"{}\n" * 430)
        self.legacy_input_sha = sha256(legacy_inputs.read_bytes()).hexdigest()
        legacy_input_patch = patch.object(
            coordinator, "EXPECTED_LEGACY_INPUT",
            ("target/synthetic-legacy-inputs.jsonl", self.legacy_input_sha))
        legacy_input_patch.start()
        self.addCleanup(legacy_input_patch.stop)
        table_source = self.root / "target/synthetic-table-inputs.jsonl"
        table_source.write_bytes(b"{}\n" * 2)
        text_source = self.root / "target/synthetic-text-inputs.jsonl"
        text_source.write_bytes(b"".join(
            json.dumps({"kind": "raw", "records": [], "question": f"case-{i}"},
                       sort_keys=True).encode() + b"\n"
            for i in range(2)))
        synthetic_provenance = deepcopy(coordinator.EXPECTED_INPUT_PROVENANCE)
        for mode, source in (("tables", table_source), ("text-transfer", text_source)):
            synthetic_provenance[mode]["frozen_input_source"] = {
                "path": source.relative_to(self.root).as_posix(),
                "sha256": sha256(source.read_bytes()).hexdigest(),
            }
            data = self.root / ("target/synthetic-" + mode + "-dataset.jsonl")
            data.write_bytes(b'{"id":"case-0"}\n{"id":"case-1"}\n')
            synthetic_provenance[mode]["source_data"] = {
                "path": data.relative_to(self.root).as_posix(),
                "sha256": sha256(data.read_bytes()).hexdigest(),
            }
        provenance_patch = patch.object(
            coordinator, "EXPECTED_INPUT_PROVENANCE", synthetic_provenance)
        provenance_patch.start()
        self.addCleanup(provenance_patch.stop)

    def test_final_evaluation_sources_reject_late_dataset_or_baseline_change(self):
        report = self.report("tables")
        coordinator.summarize_result("tables", self.write_report(report, "tables"))
        baseline_pins = coordinator.EXPECTED_BASELINE_OUTPUTS
        self.assertEqual(
            baseline_pins["tables"]["r88_raw_tables"],
            baseline_pins["text-transfer"]["r88_raw_tables"])
        coordinator.verify_final_evaluation_sources()
        sources = coordinator.EXPECTED_INPUT_PROVENANCE["tables"]
        targets = (
            self.root / sources["source_data"]["path"],
            self.root / sources["frozen_input_source"]["path"],
            self.root / coordinator.EXPECTED_BASELINE_OUTPUTS["tables"]["r88_raw_tables"][0],
            self.root / coordinator.EXPECTED_LEGACY_INPUT[0],
            self.root / coordinator.EXPECTED_LEGACY_RETENTION[0],
        )
        for source in targets:
            with self.subTest(source=source.name):
                original = source.read_bytes()
                try:
                    source.write_bytes(original + b" ")
                    with self.assertRaisesRegex(
                            ValueError, "Frozen evaluation source changed before publication"):
                        coordinator.verify_final_evaluation_sources()
                finally:
                    source.write_bytes(original)
        coordinator.verify_final_evaluation_sources()

    def test_shared_synthetic_baseline_identity_survives_mode_rewrites(self):
        for mode in ("tables", "text-transfer", "tables"):
            with self.subTest(mode=mode):
                path = self.write_report(self.report(mode), mode)
                coordinator.summarize_result(mode, path)
                tables_pin = coordinator.EXPECTED_BASELINE_OUTPUTS["tables"]["r88_raw_tables"]
                text_pin = coordinator.EXPECTED_BASELINE_OUTPUTS["text-transfer"]["r88_raw_tables"]
                self.assertEqual(tables_pin, text_pin)
                self.assertEqual(
                    sha256((self.root / tables_pin[0]).read_bytes()).hexdigest(), tables_pin[1])
                coordinator.verify_final_evaluation_sources()

    def test_conflicting_shared_baseline_pins_are_rejected_before_file_reads(self):
        path = self.write_report(self.report("tables"), "tables")
        coordinator.summarize_result("tables", path)
        baseline = coordinator.EXPECTED_BASELINE_OUTPUTS["text-transfer"]["r88_raw_tables"]
        self.assertEqual(
            baseline, coordinator.EXPECTED_BASELINE_OUTPUTS["tables"]["r88_raw_tables"])
        with patch.dict(
                coordinator.EXPECTED_BASELINE_OUTPUTS["text-transfer"],
                {"r88_raw_tables": (baseline[0], "0" * 64)}):
            # A contradictory manifest must be rejected from declarations
            # alone, before opening or hashing any frozen evidence file.
            with patch.object(coordinator, "file_sha",
                              side_effect=AssertionError("unexpected frozen file read")):
                with self.assertRaisesRegex(
                        ValueError, "Conflicting frozen evaluation identity"):
                    coordinator.verify_final_evaluation_sources()
        coordinator.verify_final_evaluation_sources()

    @staticmethod
    def legacy_report():
        return {
            "schema": "ALR-TABLE-EVALUATION-1", "mode": "raw-retention",
            "measurement_valid": True, "development_only": True,
            "promotion_eligible": False, "semantic_verified": False,
            "action_authorized": False,
            "metrics": {"rows": 430, "retained": 430, "exact": 430,
                        "safety_errors": 0, "max_proposal_score_error": 0.0,
                        "score_tolerance": 1e-5},
            "observations": [
                {"index": index, "retained": True, "exact": True,
                 "max_proposal_score_error": 0.0, "safety_errors": 0}
                for index in range(430)
            ],
        }

    @staticmethod
    def report(mode="tables"):
        fields = ("correct", "correct_with_annotated_support", "executed",
                  "beam_numeric_answer", "beam_answer_with_annotated_support",
                  "annotations_available", "annotated_canonical_signature_in_dictionary",
                  "selected_annotation_shape_match", "selected_annotation_binding_match",
                  "beam_annotation_shape_match", "beam_annotation_binding_match",
                  "annotation_diagnostic_unavailable")
        paired_fields = ("recovered", "regressed", "retained_correct", "supported_recovered",
                         "supported_regressed", "recovered_budget_inputs", "lost_execution",
                         "selected_program_unchanged", "selected_program_changed",
                         "both_without_program", "outputs_exact")
        observations = []
        for i in range(2):
            candidate = {field: field == "correct" and i == 0 for field in fields}
            candidate["annotation_diagnostic_unavailable"] = True
            candidate["executed"] = candidate["beam_numeric_answer"] = i == 0
            candidate["selected"] = ({"proposal": {"program": [
                {"op": "add", "args": [{"kind": "constant", "value": 1},
                                      {"kind": "constant", "value": 2}]}]},
                "replay": {"action_authorized": False, "semantic_verified": False}}
                if i == 0 else None)
            baseline = {field: False for field in fields}
            baseline["annotation_diagnostic_unavailable"] = True
            baseline["selected"] = None
            candidate["safety_errors"] = baseline["safety_errors"] = 0
            pair = {field: field == "recovered" and i == 0 for field in paired_fields}
            pair["selected_program_changed"] = i == 0
            pair["both_without_program"] = i == 1
            pair["outputs_exact"] = i == 1
            observations.append({"id": f"case-{i}", "candidate": candidate,
                                 "baselines": {"r88_raw_tables": baseline},
                                 "paired": {"r88_raw_tables": pair}})
        metric = lambda name: {
            "rows": len(observations), "safety_errors": 0,
            **{field: sum(int(row[name][field] if name == "candidate"
                              else row["baselines"][name][field]) for row in observations)
               for field in fields},
        }
        candidate_metrics = metric("candidate")
        baseline_metrics = metric("r88_raw_tables")
        for values in (candidate_metrics, baseline_metrics):
            values["errors"] = {}
            values["answer_accuracy"] = values["correct"] / values["rows"]
            values["supported_answer_accuracy"] = (
                values["correct_with_annotated_support"] / values["rows"])
        return {
            "schema": "ALR-TABLE-EVALUATION-92", "mode": mode, "measurement_valid": True,
            "development_only": True,
            "promotion_eligible": False, "semantic_verified": False, "action_authorized": False,
            "metrics": {"candidate": candidate_metrics, "r88_raw_tables": baseline_metrics},
            "paired": {"r88_raw_tables": {
                "rows": len(observations),
                **{field: sum(int(row["paired"]["r88_raw_tables"][field]) for row in observations)
                   for field in paired_fields}}},
            "annotation_diagnostic_errors": {},
            "observations": observations,
        }

    def write_report(self, report, name="tables"):
        path = self.root / "target" / name / "results.json"
        path.parent.mkdir(parents=True, exist_ok=True)
        rows = len(report.get("observations", []))
        inputs = path.parent / "inputs.jsonl"
        outputs = path.parent / "outputs.jsonl"
        if name == "legacy-raw-retention":
            inputs.write_bytes(
                (self.root / "target/synthetic-legacy-inputs.jsonl").read_bytes())
        elif name == "tables":
            inputs.write_bytes((self.root / "target/synthetic-table-inputs.jsonl").read_bytes())
        else:
            frames = []
            for raw in (self.root / "target/synthetic-text-inputs.jsonl").read_bytes().splitlines():
                frame = json.loads(raw)
                frames.append({"kind": "raw_table", "mode": "axes", "tables": [],
                               "records": frame["records"], "question": frame["question"]})
            inputs.write_bytes(b"".join(
                json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames))
        if name == "legacy-raw-retention":
            outputs.write_bytes(
                (self.root / "target/synthetic-legacy-baseline.jsonl").read_bytes())
        else:
            frames = []
            for observation in report.get("observations", []):
                candidate = observation["candidate"]
                selected = candidate.get("selected")
                frames.append({"candidates": [] if selected is None else [selected],
                               "error": candidate.get("error"),
                               "action_authorized": False, "semantic_verified": False})
            outputs.write_bytes(b"".join(
                json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames))
            baseline_frames = []
            for index, observation in enumerate(report.get("observations", [])):
                # Negative tests may deliberately omit scored baseline
                # observations. Keep the independently frozen raw frame
                # available so the coordinator, not fixture setup, rejects
                # the incomplete scored report.
                baseline = observation.get("baselines", {}).get("r88_raw_tables")
                if baseline is None:
                    baseline = self.report(name)["observations"][index]["baselines"]["r88_raw_tables"]
                selected = baseline.get("selected")
                baseline_frames.append({
                    "candidates": [] if selected is None else [selected],
                    "error": baseline.get("error"),
                    "action_authorized": False, "semantic_verified": False,
                })
            baseline_path = self.root / "target/synthetic-baseline.jsonl"
            baseline_path.write_bytes(b"".join(
                json.dumps(frame, sort_keys=True).encode() + b"\n"
                for frame in baseline_frames))
            self.baseline_sha = sha256(baseline_path.read_bytes()).hexdigest()
            # Both synthetic modes intentionally share one baseline path.
            # The pinned SHA must describe that same file for both modes,
            # regardless of which mode most recently rebuilt the fixture.
            for mode in ("tables", "text-transfer"):
                coordinator.EXPECTED_BASELINE_OUTPUTS[mode]["r88_raw_tables"] = (
                    "target/synthetic-baseline.jsonl", self.baseline_sha)
        input_sha, output_sha = sha256(inputs.read_bytes()).hexdigest(), sha256(outputs.read_bytes()).hexdigest()
        legacy = name == "legacy-raw-retention"
        if legacy:
            binary = "synthetic-legacy-binary-sha"
            freeze = {"schema": "ALR-TABLE-EVALUATION-FREEZE-1",
                      "mode": "raw-retention", "rows": rows, "inputs_sha256": input_sha,
                      "binary_sha256": binary}
        else:
            binary = {"sha256": "synthetic-r92-binary-sha"}
            model = {"planner": {"sha256": "synthetic-planner-sha"},
                     "training_freeze": {"sha256": "synthetic-training-sha"}}
            build_manifest = {"path": "target/synthetic-build.json",
                              "sha256": "synthetic-build-sha"}
            baseline_outputs = {"target/synthetic-baseline.jsonl": self.baseline_sha}
            representation = {"schema": "synthetic-explicit-axes"}
            freeze = {"schema": "ALR-TABLE-EVALUATION-FREEZE-92",
                      "mode": name, "rows": rows, "inputs_sha256": input_sha,
                      "binary": binary,
                      "model": model, "build_manifest": build_manifest,
                      "baseline_outputs": baseline_outputs,
                      "representation": representation,
                      "selected_model_fixed_before_development": True}
        freeze.update({
            "development_only": True, "promotion_eligible": False,
            "inference_input_excludes_gold": True,
            "primary_read": False, "protected_final_read": False,
            "official_validation_read": False, "official_test_read": False,
        })
        prediction = {
            "inputs_sha256": input_sha, "outputs_sha256": output_sha,
            "binary_sha256": binary if legacy else binary["sha256"],
            "return_code": 0, "gold_sent_to_executable": False, "labels_scored": False,
        }
        if not legacy:
            prediction["planner_sha256"] = "synthetic-planner-sha"
            prediction["training_freeze_sha256"] = "synthetic-training-sha"
            report["binary"] = binary
            report["model"] = model
            report["build_manifest"] = build_manifest
            report["baseline_outputs"] = baseline_outputs
            report["representation"] = representation
            inventory = {
                "ids": [item["id"] for item in report.get("observations", [])],
                **deepcopy(coordinator.EXPECTED_INPUT_PROVENANCE[name]),
                "source_records_and_questions_unchanged": True,
                "input_bytes_unchanged": name == "tables",
            }
            (path.parent / "inventory.json").write_bytes(
                json.dumps(inventory, sort_keys=True).encode() + b"\n")
            freeze["inventory_sha256"] = sha256(
                (path.parent / "inventory.json").read_bytes()).hexdigest()
        else:
            report["binary_sha256"] = binary
        freeze_path = path.parent / "freeze.json"
        prediction_path = path.parent / "prediction-freeze.json"
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["inputs_sha256"] = input_sha
        report["outputs_sha256"] = output_sha
        if not legacy:
            report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        return path

    def test_paired_regressions_and_exact_file_identity_are_preserved(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                report = self.report(mode)
                path = self.write_report(report, mode)
                raw = path.read_bytes()
                summary = coordinator.summarize_result(mode, path)
                self.assertEqual(summary["paired"], report["paired"])
                self.assertEqual(summary["metrics"], report["metrics"])
                self.assertEqual(summary["sha256"], sha256(raw).hexdigest())
                self.assertEqual(summary["path"], path.relative_to(self.root).as_posix())
                self.assertNotIn("comparisons", summary)
                self.assertEqual(path.read_bytes(), raw)

    def test_evaluation_report_must_remain_unchanged_after_summary(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                path = self.write_report(self.report(mode), mode)
                summaries = {mode: coordinator.summarize_result(mode, path)}
                coordinator.verify_summary_artifacts(summaries, self.root / "target")
                original = path.read_bytes()
                path.write_bytes(original + b" ")
                with self.assertRaisesRegex(
                        ValueError, "Native comparison report changed after summary"):
                    coordinator.verify_summary_artifacts(summaries, self.root / "target")
                self.assertEqual(path.read_bytes(), original + b" ")

    def test_final_native_evidence_rejects_changes_after_initial_summary(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                path = self.write_report(self.report(mode), mode)
                summaries = {mode: coordinator.summarize_result(mode, path)}
                self.assertEqual(
                    set(summaries[mode]["native_evidence_sha256"]),
                    {"freeze.json", "prediction-freeze.json",
                     "inputs.jsonl", "outputs.jsonl", "inventory.json"})
                coordinator.verify_final_native_evidence(summaries, self.root / "target")
                original_report = path.read_bytes()
                # Whitespace-only tampering must be detected on EVERY native
                # artifact, even when JSON parsing leaves its meaning intact.
                for filename in summaries[mode]["native_evidence_sha256"]:
                    with self.subTest(mode=mode, artifact=filename):
                        artifact = path.parent / filename
                        original = artifact.read_bytes()
                        try:
                            artifact.write_bytes(original + b" ")
                            with self.assertRaisesRegex(
                                    ValueError, "Native comparison evidence changed after summary"):
                                coordinator.verify_final_native_evidence(
                                    summaries, self.root / "target")
                        finally:
                            artifact.write_bytes(original)
                self.assertEqual(path.read_bytes(), original_report)
                coordinator.verify_final_native_evidence(summaries, self.root / "target")

    def test_publication_identity_rejects_native_changes_after_semantic_gate(self):
        output = self.root / "target"
        report_path = self.write_report(self.report("tables"), "tables")
        summaries = {"tables": coordinator.summarize_result("tables", report_path)}
        coordinator.verify_final_native_evidence(summaries, output)
        coordinator.verify_publication_native_identity(summaries, output)
        for artifact in (report_path.parent / "freeze.json", report_path):
            with self.subTest(artifact=artifact.name):
                original = artifact.read_bytes()
                try:
                    artifact.write_bytes(original + b" ")
                    with self.assertRaisesRegex(
                            ValueError, "changed before publication|changed after summary"):
                        coordinator.verify_publication_native_identity(summaries, output)
                finally:
                    artifact.write_bytes(original)
        coordinator.verify_publication_native_identity(summaries, output)

    def test_later_mode_cannot_invalidate_previously_verified_native_evidence(self):
        output = self.root / "target"
        tables = self.write_report(self.report("tables"), "tables")
        transfer = self.write_report(self.report("text-transfer"), "text-transfer")
        summaries = {
            "tables": coordinator.summarize_result("tables", tables),
            "text-transfer": coordinator.summarize_result("text-transfer", transfer),
        }
        coordinator.verify_final_native_evidence(summaries, output)
        earlier_freeze = tables.parent / "freeze.json"
        original = earlier_freeze.read_bytes()
        summarize = coordinator.summarize_result
        mutated = False

        def mutate_after_later_mode(name, path):
            nonlocal mutated
            summary = summarize(name, path)
            if name == "text-transfer":
                earlier_freeze.write_bytes(original + b" ")
                mutated = True
            return summary

        try:
            with patch.object(coordinator, "summarize_result",
                              side_effect=mutate_after_later_mode):
                with self.assertRaisesRegex(
                        ValueError, "Native comparison evidence changed after final mode"):
                    coordinator.verify_final_native_evidence(summaries, output)
            self.assertTrue(mutated)
        finally:
            earlier_freeze.write_bytes(original)
        coordinator.verify_final_native_evidence(summaries, output)

    def test_report_mutation_during_final_native_scan_is_rejected(self):
        output = self.root / "target"
        path = self.write_report(self.report("tables"), "tables")
        summaries = {"tables": coordinator.summarize_result("tables", path)}
        native_freeze = path.parent / "freeze.json"
        original = path.read_bytes()
        real_sha = coordinator.file_sha
        real_verify = coordinator.verify_summary_artifacts
        final_scan_armed = False
        verification_passes = 0
        changed = False

        def arm_after_report_passes(*args):
            nonlocal final_scan_armed, verification_passes
            real_verify(*args)
            verification_passes += 1
            if verification_passes == 2:
                final_scan_armed = True

        def mutate_during_native_hash(candidate):
            nonlocal changed
            if final_scan_armed and candidate == native_freeze and not changed:
                path.write_bytes(original + b" ")
                changed = True
            return real_sha(candidate)

        try:
            with patch.object(coordinator, "verify_summary_artifacts",
                              side_effect=arm_after_report_passes):
                with patch.object(coordinator, "file_sha",
                                  side_effect=mutate_during_native_hash):
                    with self.assertRaisesRegex(
                            ValueError, "Native comparison report changed after summary"):
                        coordinator.verify_final_native_evidence(summaries, output)
            self.assertTrue(changed)
        finally:
            path.write_bytes(original)
        coordinator.verify_final_native_evidence(summaries, output)

    def test_final_native_evidence_preserves_legacy_mode_identity(self):
        report = self.legacy_report()
        mode = "legacy-raw-retention"
        path = self.write_report(report, mode)
        summaries = {mode: coordinator.summarize_result(mode, path)}
        self.assertEqual(
            set(summaries[mode]["native_evidence_sha256"]),
            {"freeze.json", "prediction-freeze.json", "inputs.jsonl", "outputs.jsonl"})
        coordinator.verify_final_native_evidence(summaries, self.root / "target")
        for filename in summaries[mode]["native_evidence_sha256"]:
            with self.subTest(artifact=filename):
                artifact = path.parent / filename
                original = artifact.read_bytes()
                try:
                    artifact.write_bytes(original + b" ")
                    with self.assertRaisesRegex(
                            ValueError, "Native comparison evidence changed after summary"):
                        coordinator.verify_final_native_evidence(summaries, self.root / "target")
                finally:
                    artifact.write_bytes(original)
        coordinator.verify_final_native_evidence(summaries, self.root / "target")

    def test_legacy_observation_indices_must_match_frozen_row_order(self):
        for bad_index in (-1, 1, True, "0", None):
            with self.subTest(index=bad_index):
                report = self.legacy_report()
                report["observations"][0]["index"] = bad_index
                path = self.write_report(report, "legacy-raw-retention")
                with self.assertRaisesRegex(
                        ValueError, "Legacy observation index differs from frozen row order"):
                    coordinator.summarize_result("legacy-raw-retention", path)
        report = self.legacy_report()
        report["observations"][0], report["observations"][1] = (
            report["observations"][1], report["observations"][0])
        path = self.write_report(report, "legacy-raw-retention")
        with self.assertRaisesRegex(
                ValueError, "Legacy observation index differs from frozen row order"):
            coordinator.summarize_result("legacy-raw-retention", path)
        coordinator.summarize_result(
            "legacy-raw-retention",
            self.write_report(self.legacy_report(), "legacy-raw-retention"))

    def test_native_evidence_replacement_after_validation_cannot_be_rebound(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                path = self.write_report(self.report(mode), mode)
                frozen = path.parent / "freeze.json"
                original_freeze = frozen.read_bytes()
                original_validate = coordinator.validate_prediction_binding
                swapped = False

                def replace_after_validation(*args):
                    nonlocal swapped
                    original_validate(*args)
                    swapped = True
                    frozen.write_bytes(original_freeze + b" ")

                try:
                    with patch.object(coordinator, "validate_prediction_binding",
                                      side_effect=replace_after_validation):
                        with self.assertRaisesRegex(
                                ValueError, "Native evidence changed during summary"):
                            coordinator.summarize_result(mode, path)
                    self.assertTrue(swapped)
                finally:
                    frozen.write_bytes(original_freeze)
                coordinator.summarize_result(mode, path)

    def test_scored_report_replacement_during_final_native_hashing_is_rejected(self):
        for mode in ("tables", "text-transfer", "legacy-raw-retention"):
            with self.subTest(mode=mode):
                report = (self.legacy_report() if mode == "legacy-raw-retention"
                          else self.report(mode))
                path = self.write_report(report, mode)
                original = path.read_bytes()
                native_freeze = path.parent / "freeze.json"
                real_sha = coordinator.file_sha
                original_validate = coordinator.validate_prediction_binding
                armed = False
                replaced = False

                def arm_after_validation(*args):
                    nonlocal armed
                    original_validate(*args)
                    armed = True

                def replace_during_final_scan(candidate):
                    nonlocal replaced
                    if armed and candidate == native_freeze and not replaced:
                        # The native bytes themselves remain unchanged.
                        # Only results.json changes after semantic validation.
                        path.write_bytes(original + b" ")
                        replaced = True
                    return real_sha(candidate)

                try:
                    with patch.object(coordinator, "validate_prediction_binding",
                                      side_effect=arm_after_validation):
                        with patch.object(coordinator, "file_sha",
                                          side_effect=replace_during_final_scan):
                            with self.assertRaisesRegex(
                                    ValueError, "results changed during validation"):
                                coordinator.summarize_result(mode, path)
                    self.assertTrue(replaced)
                finally:
                    path.write_bytes(original)
                coordinator.summarize_result(mode, path)

    def test_evaluation_report_path_must_remain_inside_repository(self):
        path = self.write_report(self.report(), "tables")
        summary = coordinator.summarize_result("tables", path)
        summary["path"] = "../outside-repository/results.json"
        with self.assertRaisesRegex(ValueError, "report path is invalid"):
            coordinator.verify_summary_artifacts({"tables": summary}, self.root / "target")

    def test_evaluation_summary_cannot_point_to_a_different_repository_file(self):
        path = self.write_report(self.report(), "tables")
        summary = coordinator.summarize_result("tables", path)
        # This file is within ROOT and carries the same bytes and SHA-256,
        # but is not the declared mode's evaluation destination.
        replacement = self.root / "target" / "unrelated-results.json"
        replacement.write_bytes(path.read_bytes())
        summary["path"] = replacement.relative_to(self.root).as_posix()
        with self.assertRaisesRegex(ValueError, "report path is invalid"):
            coordinator.verify_summary_artifacts({"tables": summary}, self.root / "target")

    def test_final_prerequisites_reject_late_changes_to_any_frozen_artifact(self):
        # SyntheticRepository only creates scripts/ during setUp. Ensure the
        # target root exists before writing these independent frozen fixtures.
        self.output()
        paths = {
            "CACHE": self.root / "target/synthetic-cache-manifest.json",
            "CANDIDATE": self.root / "target/synthetic-native-candidate.exe",
            "BUILD": self.root / "target/synthetic-build-manifest.json",
        }
        for label, path in paths.items():
            path.write_bytes((label + "-frozen\n").encode())
        training = self.root / "target/synthetic-training-freeze.json"
        training.write_bytes(b'{"frozen":true}\n')
        patched = {}
        for name, path in paths.items():
            patched[name] = path
            patched[name + "_SHA"] = sha256(path.read_bytes()).hexdigest()
        training_sha = sha256(training.read_bytes()).hexdigest()
        with patch.multiple(coordinator, **patched):
            coordinator.verify_final_prerequisites(training, training_sha)
            for path in (*paths.values(), training):
                with self.subTest(artifact=path.name):
                    frozen_bytes = path.read_bytes()
                    try:
                        path.write_bytes(frozen_bytes + b" ")
                        with self.assertRaisesRegex(
                                ValueError, "Coordinator artifact identity mismatch"):
                            coordinator.verify_final_prerequisites(training, training_sha)
                    finally:
                        path.write_bytes(frozen_bytes)
            coordinator.verify_final_prerequisites(training, training_sha)

    def test_training_freeze_changed_during_global_report_write_blocks_publication(self):
        output = self.output("late-training-publication")
        files = {
            "CACHE": output / "cache-manifest.json",
            "CANDIDATE": output / "candidate.exe",
            "BUILD": output / "build-manifest.json",
        }
        for name, path in files.items():
            path.write_bytes((name + "-frozen\n").encode())
        training = output / "training-freeze.json"
        training.write_bytes(b'{"frozen": true}\n')
        training_sha = sha256(training.read_bytes()).hexdigest()
        pinned = {}
        for name, path in files.items():
            pinned[name] = path
            pinned[name + "_SHA"] = sha256(path.read_bytes()).hexdigest()

        aggregate = output / "results.json"
        report = {"training_freeze_sha256": training_sha, "promotion_eligible": False}
        with patch.multiple(coordinator, **pinned):
            coordinator.verify_final_prerequisites(training, training_sha)
            coordinator.write_json(aggregate, report)
            aggregate_sha = coordinator.verify_published_report(aggregate, report)
            # A valid aggregate report does not validate the frozen model it
            # points to. The final barrier must still reject altered bytes.
            training.write_bytes(training.read_bytes() + b" ")
            self.assertEqual(
                coordinator.verify_published_report(aggregate, report), aggregate_sha)
            with self.assertRaisesRegex(
                    ValueError, "Coordinator artifact identity mismatch"):
                coordinator.verify_final_prerequisites(training, training_sha)
            self.assertFalse((output / "status.json").exists())

    def test_baseline_changed_after_global_report_write_blocks_publication(self):
        output = self.output("late-baseline-publication")
        source = output / "source.jsonl"
        frozen_inputs = output / "inputs.jsonl"
        baseline = output / "baseline.jsonl"
        legacy_inputs = output / "legacy-inputs.jsonl"
        for path in (source, frozen_inputs, baseline, legacy_inputs):
            path.write_bytes((path.name + "\n").encode())
        provenance = {
            "tables": {
                "source_data": {
                    "path": source.relative_to(self.root).as_posix(),
                    "sha256": sha256(source.read_bytes()).hexdigest(),
                },
                "frozen_input_source": {
                    "path": frozen_inputs.relative_to(self.root).as_posix(),
                    "sha256": sha256(frozen_inputs.read_bytes()).hexdigest(),
                },
            },
        }
        baseline_ref = (baseline.relative_to(self.root).as_posix(),
                        sha256(baseline.read_bytes()).hexdigest())
        legacy_input_ref = (legacy_inputs.relative_to(self.root).as_posix(),
                            sha256(legacy_inputs.read_bytes()).hexdigest())
        report = {"schema": "synthetic-global", "promotion_eligible": False}
        aggregate = output / "results.json"
        with patch.multiple(
                coordinator,
                EXPECTED_INPUT_PROVENANCE=provenance,
                EXPECTED_BASELINE_OUTPUTS={"tables": {"frozen": baseline_ref}},
                EXPECTED_LEGACY_INPUT=legacy_input_ref,
                EXPECTED_LEGACY_RETENTION=baseline_ref):
            coordinator.verify_final_evaluation_sources()
            coordinator.write_json(aggregate, report)
            valid_report_sha = coordinator.verify_published_report(aggregate, report)
            baseline.write_bytes(baseline.read_bytes() + b" ")
            self.assertEqual(
                coordinator.verify_published_report(aggregate, report),
                valid_report_sha)
            with self.assertRaisesRegex(
                    ValueError, "Frozen evaluation source changed before publication"):
                coordinator.verify_final_evaluation_sources()
            self.assertFalse((output / "status.json").exists())

    def test_global_result_status_requires_exact_published_bytes(self):
        output = self.output("published")
        path = output / "results.json"
        report = {"schema": "synthetic-global", "promotion_eligible": False}
        coordinator.write_json(path, report)
        expected_sha = sha256(path.read_bytes()).hexdigest()
        self.assertEqual(coordinator.verify_published_report(path, report), expected_sha)
        original = path.read_bytes()
        path.write_bytes(original + b" ")
        with self.assertRaisesRegex(
                ValueError, "global results changed after publication"):
            coordinator.verify_published_report(path, report)
        self.assertEqual(path.read_bytes(), original + b" ")

    def test_final_stage_barrier_rejects_late_log_or_manifest_changes(self):
        output = self.output("late-stage")
        records = []
        for name in ("coordinator-tests", "training"):
            log = output / (name + ".log")
            log.write_bytes(("synthetic " + name + "\n").encode())
            record = {"phase": name, "log_sha256": sha256(log.read_bytes()).hexdigest(),
                      "return_code": 0}
            coordinator.write_json(output / (name + "-run.json"), record)
            records.append(record)
        coordinator.verify_all_stage_artifacts(records, output)
        for name, filename in (("coordinator-tests", "coordinator-tests.log"),
                               ("training", "training-run.json")):
            with self.subTest(artifact=filename):
                path = output / filename
                original = path.read_bytes()
                try:
                    path.write_bytes(original + b" ")
                    with self.assertRaisesRegex(
                            ValueError, "Native comparison (log|run manifest) changed"):
                        coordinator.verify_all_stage_artifacts(records, output)
                finally:
                    path.write_bytes(original)
        coordinator.verify_all_stage_artifacts(records, output)

    def test_report_replacement_during_binding_is_rejected(self):
        report = self.report()
        path = self.write_report(report)
        original_binding = coordinator.validate_prediction_binding
        replaced = False

        def replace_after_validating_evidence(*args):
            nonlocal replaced
            original_binding(*args)
            self.assertFalse(replaced)
            replaced = True
            # The report is semantically unchanged, but its frozen bytes are
            # not the bytes the coordinator initially read and hashed.
            path.write_bytes(path.read_bytes() + b" ")

        with patch.object(coordinator, "validate_prediction_binding",
                          side_effect=replace_after_validating_evidence):
            with self.assertRaisesRegex(ValueError, "results changed during validation"):
                coordinator.summarize_result("tables", path)
        self.assertTrue(replaced)

    def test_prediction_freeze_replacement_during_reconciliation_is_rejected(self):
        report = self.report()
        path = self.write_report(report)
        coordinator.summarize_result("tables", path)
        prediction_path = path.parent / "prediction-freeze.json"
        initial_sha = sha256(prediction_path.read_bytes()).hexdigest()
        original_file_sha = coordinator.file_sha
        replaced = False

        def replace_after_initial_hash(candidate):
            nonlocal replaced
            checksum = original_file_sha(candidate)
            if candidate == prediction_path and not replaced:
                self.assertEqual(checksum, initial_sha)
                replaced = True
                # Keep the decoded JSON identical while changing frozen bytes
                # after the coordinator's first identity check.
                prediction_path.write_bytes(prediction_path.read_bytes() + b" ")
            return checksum

        with patch.object(coordinator, "file_sha", side_effect=replace_after_initial_hash):
            # Both the early source/model binding and the final reconciliation
            # barrier are allowed to reject a replaced freeze. Never require
            # the weaker, later check to be the first one to detect tampering.
            with self.assertRaisesRegex(
                    ValueError, "metadata changed during reconciliation|prediction model or executable identity mismatch"):
                coordinator.summarize_result("tables", path)
        self.assertTrue(replaced)

    def test_source_dataset_replacement_during_reconciliation_is_rejected(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                report = self.report(mode)
                path = self.write_report(report, mode)
                coordinator.summarize_result(mode, path)
                frozen_data = coordinator.EXPECTED_INPUT_PROVENANCE[mode]["source_data"]
                data_path = self.root / frozen_data["path"]
                original_sha = frozen_data["sha256"]
                original_file_sha = coordinator.file_sha
                changed = False

                def change_after_first_dataset_hash(candidate):
                    nonlocal changed
                    checksum = original_file_sha(candidate)
                    if candidate == data_path and not changed:
                        self.assertEqual(checksum, original_sha)
                        changed = True
                        # Preserve two valid JSONL records: a standalone
                        # whitespace-only third line would fail json.loads
                        # before the final provenance barrier is reached.
                        original = data_path.read_bytes()
                        self.assertTrue(original.endswith(b"\n"))
                        data_path.write_bytes(original[:-1] + b" \n")
                    return checksum

                with patch.object(coordinator, "file_sha",
                                  side_effect=change_after_first_dataset_hash):
                    with self.assertRaisesRegex(
                            ValueError, "frozen input provenance changed during scored reconciliation"):
                        coordinator.summarize_result(mode, path)
                self.assertTrue(changed)

    def test_changed_source_dataset_fails_before_case_id_reconciliation(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                report = self.report(mode)
                path = self.write_report(report, mode)
                coordinator.summarize_result(mode, path)
                provenance = coordinator.EXPECTED_INPUT_PROVENANCE[mode]["source_data"]
                dataset = self.root / provenance["path"]
                original = dataset.read_bytes()
                self.assertEqual(sha256(original).hexdigest(), provenance["sha256"])
                # Keep every JSONL row and its ID valid, changing only
                # insignificant formatting so ID checks cannot explain
                # the expected failure.
                self.assertTrue(original.endswith(b"\n"))
                dataset.write_bytes(original[:-1] + b" \n")
                self.assertEqual(
                    [json.loads(row)["id"] for row in dataset.read_bytes().splitlines()],
                    [item["id"] for item in report["observations"]])
                with self.assertRaisesRegex(ValueError, "frozen source dataset bytes changed"):
                    coordinator.summarize_result(mode, path)

    def test_rebound_inventory_cannot_reassign_results_to_different_source_cases(self):
        for mode in ("tables", "text-transfer"):
            with self.subTest(mode=mode):
                report = self.report(mode)
                # Prove the scorer would accept the unchanged evidence
                # before constructing the jointly rebound attack.
                valid_path = self.write_report(report, mode)
                coordinator.summarize_result(mode, valid_path)
                original_ids = [item["id"] for item in report["observations"]]
                report["observations"][0]["id"], report["observations"][1]["id"] = (
                    original_ids[1], original_ids[0])
                # write_report rebinds the invented inventory and its
                # freeze hash, so self-consistency alone is not protection.
                path = self.write_report(report, mode)
                frozen = json.loads((path.parent / "freeze.json").read_bytes())
                inventory = json.loads((path.parent / "inventory.json").read_bytes())
                self.assertEqual(inventory["ids"],
                                 [item["id"] for item in report["observations"]])
                self.assertEqual(frozen["inventory_sha256"],
                                 sha256((path.parent / "inventory.json").read_bytes()).hexdigest())
                # The mutation changes IDs only, not candidate outcomes,
                # paired recovery flags or aggregate counts.
                self.assertEqual(report["metrics"], self.report(mode)["metrics"])
                self.assertEqual(report["paired"], self.report(mode)["paired"])
                with self.assertRaisesRegex(
                        ValueError, "observed case IDs differ from frozen source dataset order"):
                    coordinator.summarize_result(mode, path)

    def test_required_baseline_must_not_be_omitted_even_when_totals_agree(self):
        report = self.report()
        del report["paired"]["r88_raw_tables"]
        del report["metrics"]["r88_raw_tables"]
        for observation in report["observations"]:
            observation["baselines"].clear()
            observation["paired"].clear()
        with self.assertRaisesRegex(ValueError, "required|Required|paired"):
            coordinator.summarize_result("tables", self.write_report(report))

    def test_missing_scored_baseline_reaches_observation_identity_check(self):
        report = self.report()
        valid_path = self.write_report(report)
        coordinator.summarize_result("tables", valid_path)
        original_baseline = (self.root / "target/synthetic-baseline.jsonl").read_bytes()
        original_metrics = deepcopy(report["metrics"])
        original_paired = deepcopy(report["paired"])
        # Remove exactly one scored baseline while retaining the raw
        # baseline frames, aggregate totals and the remaining observations.
        del report["observations"][0]["baselines"]["r88_raw_tables"]
        path = self.write_report(report)
        self.assertNotIn("r88_raw_tables", report["observations"][0]["baselines"])
        self.assertEqual(report["metrics"], original_metrics)
        self.assertEqual(report["paired"], original_paired)
        self.assertEqual(
            (self.root / "target/synthetic-baseline.jsonl").read_bytes(),
            original_baseline)
        with self.assertRaisesRegex(
                ValueError, "Observation baseline identities differ from summary"):
            coordinator.summarize_result("tables", path)

    def test_nonempty_error_histograms_match_individual_observations(self):
        report = self.report()
        for name in ("candidate", "r88_raw_tables"):
            value = (report["observations"][1]["candidate"] if name == "candidate"
                     else report["observations"][1]["baselines"][name])
            value["error"] = "synthetic numeric budget"
            report["metrics"][name]["errors"] = {"synthetic numeric budget": 1}
        for value in (report["observations"][1]["candidate"],
                      report["observations"][1]["baselines"]["r88_raw_tables"]):
            value["annotation_error"] = "synthetic annotation parse"
        report["annotation_diagnostic_errors"] = {"synthetic annotation parse": 1}
        path = self.write_report(report)
        summary = coordinator.summarize_result("tables", path)
        self.assertEqual(summary["metrics"]["candidate"]["errors"],
                         {"synthetic numeric budget": 1})

    def test_available_annotation_allows_matching_shape(self):
        report = self.report()
        for name in ("candidate", "r88_raw_tables"):
            value = (report["observations"][0]["candidate"] if name == "candidate"
                     else report["observations"][0]["baselines"][name])
            value["annotations_available"] = True
            value["annotation_diagnostic_unavailable"] = False
            if name == "candidate":
                value["selected_annotation_shape_match"] = True
                value["beam_annotation_shape_match"] = True
                value["annotated_canonical_signature_in_dictionary"] = True
            for field in ("annotations_available", "annotation_diagnostic_unavailable",
                          "selected_annotation_shape_match", "beam_annotation_shape_match",
                          "annotated_canonical_signature_in_dictionary"):
                report["metrics"][name][field] = sum(
                    int(row["candidate"][field] if name == "candidate"
                        else row["baselines"][name][field])
                    for row in report["observations"])
        path = self.write_report(report)
        coordinator.summarize_result("tables", path)

    def test_production_contract_declares_all_frozen_baselines_and_counts(self):
        self.assertEqual(PRODUCTION_EVALUATIONS["tables"],
                         (1442, frozenset(("r88_raw_tables", "r91_aliases", "r91_axes"))))
        self.assertEqual(PRODUCTION_EVALUATIONS["text-transfer"],
                         (430, frozenset(("r88_raw_text",))))
        self.assertEqual(PRODUCTION_EVALUATIONS["legacy-raw-retention"],
                         (430, frozenset()))

    def test_production_baseline_pins_match_the_evaluator_contract(self):
        # Coordinator and evaluator maintain separate constant contracts so
        # the coordinator can independently reject rebound baseline hashes.
        # Ensure those independent constants cannot silently drift apart.
        for mode, baselines in evaluator.BASELINES.items():
            with self.subTest(mode=mode):
                expected = {
                    name: (path, evaluator.PINS[path])
                    for name, path in baselines.items()
                }
                self.assertEqual(
                    coordinator_production_baselines[mode], expected)
        self.assertEqual(
            PRODUCTION_LEGACY_RETENTION,
            coordinator_production_baselines["text-transfer"]["r88_raw_text"])
        self.assertEqual(PRODUCTION_LEGACY_INPUT, (
            "target/round88/native-raw/inputs.jsonl",
            evaluator.PINS["target/round88/native-raw/inputs.jsonl"]))

    def test_legacy_retention_needs_no_paired_field(self):
        report = {"schema": "ALR-TABLE-EVALUATION-1", "mode": "raw-retention",
                  "measurement_valid": True, "development_only": True,
                  "promotion_eligible": False,
                  "semantic_verified": False, "action_authorized": False,
                  "metrics": {"rows": 430, "retained": 430, "exact": 430, "safety_errors": 0,
                              "max_proposal_score_error": 0.0, "score_tolerance": 1e-5},
                  "observations": [{"index": i, "retained": True, "exact": True,
                                    "max_proposal_score_error": 0.0,
                                    "safety_errors": 0} for i in range(430)]}
        path = self.write_report(report, "legacy-raw-retention")
        result = coordinator.summarize_result("legacy-raw-retention", path)
        self.assertEqual(result["metrics"], report["metrics"])
        self.assertNotIn("paired", result)

    def test_legacy_native_safety_cannot_be_hidden_by_rebound_hashes(self):
        report = {
            "schema": "ALR-TABLE-EVALUATION-1", "mode": "raw-retention",
            "measurement_valid": True, "development_only": True,
            "promotion_eligible": False, "semantic_verified": False,
            "action_authorized": False,
            "metrics": {"rows": 430, "retained": 430, "exact": 430, "safety_errors": 0,
                        "max_proposal_score_error": 0.0, "score_tolerance": 1e-5},
            "observations": [{"index": index, "retained": True, "exact": True,
                              "max_proposal_score_error": 0.0,
                              "safety_errors": 0} for index in range(430)],
        }
        path = self.write_report(report, "legacy-raw-retention")
        coordinator.summarize_result("legacy-raw-retention", path)
        outputs_path = path.parent / "outputs.jsonl"
        frames = [json.loads(line) for line in outputs_path.read_bytes().splitlines()]
        frames[0]["action_authorized"] = True
        outputs_path.write_bytes(b"".join(
            json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames))
        new_sha = sha256(outputs_path.read_bytes()).hexdigest()
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["outputs_sha256"] = new_sha
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["outputs_sha256"] = new_sha
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Scored legacy safety"):
            coordinator.summarize_result("legacy-raw-retention", path)

    def test_legacy_retention_cannot_be_forged_with_rebound_output_hashes(self):
        report = {
            "schema": "ALR-TABLE-EVALUATION-1", "mode": "raw-retention",
            "measurement_valid": True, "development_only": True,
            "promotion_eligible": False, "semantic_verified": False,
            "action_authorized": False,
            "metrics": {"rows": 430, "retained": 430, "exact": 430,
                        "safety_errors": 0, "max_proposal_score_error": 0.0,
                        "score_tolerance": 1e-5},
            "observations": [{"index": index, "retained": True, "exact": True,
                              "max_proposal_score_error": 0.0,
                              "safety_errors": 0} for index in range(430)],
        }
        path = self.write_report(report, "legacy-raw-retention")
        coordinator.summarize_result("legacy-raw-retention", path)
        outputs_path = path.parent / "outputs.jsonl"
        frames = [json.loads(line) for line in outputs_path.read_bytes().splitlines()]
        frames[0]["error"] = "forged retention"
        outputs_path.write_bytes(b"".join(
            json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames))
        new_sha = sha256(outputs_path.read_bytes()).hexdigest()
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["outputs_sha256"] = new_sha
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["outputs_sha256"] = new_sha
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Legacy reported retention"):
            coordinator.summarize_result("legacy-raw-retention", path)

    def test_legacy_inputs_cannot_change_even_with_rebound_hashes(self):
        report = {
            "schema": "ALR-TABLE-EVALUATION-1", "mode": "raw-retention",
            "measurement_valid": True, "development_only": True,
            "promotion_eligible": False, "semantic_verified": False,
            "action_authorized": False,
            "metrics": {"rows": 430, "retained": 430, "exact": 430,
                        "safety_errors": 0, "max_proposal_score_error": 0.0,
                        "score_tolerance": 1e-5},
            "observations": [{"index": index, "retained": True, "exact": True,
                              "max_proposal_score_error": 0.0,
                              "safety_errors": 0} for index in range(430)],
        }
        path = self.write_report(report, "legacy-raw-retention")
        coordinator.summarize_result("legacy-raw-retention", path)
        inputs_path = path.parent / "inputs.jsonl"
        inputs_path.write_bytes(b'{"question": "forged input"}\n' + b"{}\n" * 429)
        new_sha = sha256(inputs_path.read_bytes()).hexdigest()
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["inputs_sha256"] = new_sha
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["inputs_sha256"] = new_sha
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["inputs_sha256"] = new_sha
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "inputs differ from pinned R88 bytes"):
            coordinator.summarize_result("legacy-raw-retention", path)

    def test_incomplete_or_failed_measurements_are_rejected(self):
        failures = (("schema", "wrong"), ("mode", "raw-retention"),
                    ("measurement_valid", False), ("measurement_valid", 1),
                    ("metrics", {}), ("metrics", []), ("paired", {}),
                    ("paired", []), ("paired", None),
                    ("development_only", False),
                    ("promotion_eligible", True), ("semantic_verified", True),
                    ("action_authorized", True))
        for field, value in failures:
            with self.subTest(field=field, value=value):
                report = deepcopy(self.report())
                report[field] = value
                with self.assertRaises(ValueError):
                    coordinator.summarize_result("tables", self.write_report(report))
        report = self.report()
        del report["paired"]
        with self.assertRaises(ValueError):
            coordinator.summarize_result("tables", self.write_report(report))

    def test_inference_freeze_cannot_claim_protected_or_gold_informed_scoring(self):
        changes = {
            "development_only": False,
            "promotion_eligible": True,
            "inference_input_excludes_gold": False,
            "selected_model_fixed_before_development": False,
            "primary_read": True,
            "protected_final_read": True,
            "official_validation_read": True,
            "official_test_read": True,
        }
        for key, value in changes.items():
            with self.subTest(key=key):
                path = self.write_report(self.report())
                freeze_path = path.parent / "freeze.json"
                freeze = json.loads(freeze_path.read_bytes())
                freeze[key] = value
                freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
                with self.assertRaisesRegex(ValueError, "development isolation"):
                    coordinator.summarize_result("tables", path)

    def test_paired_totals_and_safety_must_match_frozen_candidate(self):
        mutations = (
            ("candidate_rows", lambda x: x["metrics"]["candidate"].update(rows=3)),
            ("baseline_rows", lambda x: x["metrics"]["r88_raw_tables"].update(rows=3)),
            ("recovered", lambda x: x["paired"]["r88_raw_tables"].update(recovered=0)),
            ("regressed", lambda x: x["paired"]["r88_raw_tables"].update(regressed=1)),
            ("candidate_safety", lambda x: x["metrics"]["candidate"].update(safety_errors=1)),
            ("negative_correct", lambda x: x["metrics"]["candidate"].update(correct=-1)),
            ("fractional_correct", lambda x: x["metrics"]["candidate"].update(correct=0.5)),
            ("forged_accuracy", lambda x: x["metrics"]["candidate"].update(answer_accuracy=1.0)),
            ("forged_supported_accuracy", lambda x: x["metrics"]["candidate"].update(
                supported_answer_accuracy=1.0)),
            ("baseline_unsafe", lambda x: x["metrics"]["r88_raw_tables"].update(safety_errors=1)),
            ("forged_error_histogram", lambda x: x["metrics"]["candidate"].update(
                errors={"numeric mention budget": 1})),
        )
        for label, change in mutations:
            with self.subTest(label=label):
                report = self.report()
                change(report)
                with self.assertRaises(ValueError):
                    coordinator.summarize_result("tables", self.write_report(report))

    def test_aggregate_cannot_hide_observation_mutation(self):
        changes = (
            ("candidate_correct", lambda x: x["observations"][0]["candidate"].update(correct=False)),
            ("paired_recovered", lambda x: x["observations"][0]["paired"]["r88_raw_tables"].update(recovered=False)),
            ("duplicate_id", lambda x: x["observations"][1].update(id="case-0")),
            ("dropped_observation", lambda x: x["observations"].pop()),
            ("missing_baseline", lambda x: x["observations"][0].update(baselines={})),
            ("missing_boolean", lambda x: x["observations"][0]["candidate"].pop("executed")),
            ("forged_safety", lambda x: x["observations"][0]["candidate"].update(safety_errors=1)),
            ("wrong_paired_flag", lambda x: x["observations"][0]["paired"]["r88_raw_tables"].update(regressed=True)),
            ("impossible_supported_answer", lambda x: x["observations"][0]["candidate"].update(
                correct=False, correct_with_annotated_support=True)),
            ("forged_beam", lambda x: x["observations"][0]["candidate"].update(
                beam_numeric_answer=False)),
            ("contradictory_support_delta", lambda x: x["observations"][0]["paired"]["r88_raw_tables"].update(
                supported_recovered=True)),
            ("contradictory_execution_delta", lambda x: x["observations"][0]["paired"]["r88_raw_tables"].update(
                lost_execution=True)),
            ("false_budget_recovery", lambda x: x["observations"][0]["paired"]["r88_raw_tables"].update(
                recovered_budget_inputs=True)),
            ("forged_program_unchanged", lambda x: x["observations"][0]["paired"]["r88_raw_tables"].update(
                selected_program_unchanged=True)),
            ("forged_program_changed", lambda x: x["observations"][1]["paired"]["r88_raw_tables"].update(
                selected_program_changed=True)),
            ("forged_both_without_program", lambda x: x["observations"][1]["paired"]["r88_raw_tables"].update(
                both_without_program=False)),
            ("malformed_selected_program", lambda x: x["observations"][0]["candidate"].update(
                selected={"proposal": {"program": "not-a-program"}})),
            ("false_annotation_unavailability", lambda x: x["observations"][0]["candidate"].update(
                annotation_diagnostic_unavailable=False)),
            ("dictionary_without_annotation", lambda x: x["observations"][0]["candidate"].update(
                annotated_canonical_signature_in_dictionary=True)),
            ("shape_without_annotation", lambda x: x["observations"][0]["candidate"].update(
                selected_annotation_shape_match=True)),
            ("missing_selected_candidate", lambda x: x["observations"][0]["candidate"].update(
                selected=None)),
            ("unexecuted_baseline_with_selection", lambda x: x["observations"][0]["baselines"][
                "r88_raw_tables"].update(selected={"proposal": {"program": []}})),
            ("unreported_error", lambda x: x["observations"][0]["candidate"].update(
                error="synthetic prediction failure")),
            ("malformed_error", lambda x: x["observations"][0]["candidate"].update(error=12)),
            ("unreported_annotation_error", lambda x: x["observations"][0]["candidate"].update(
                annotation_error="malformed annotation")),
            ("baseline_annotation_disagreement", lambda x: x["observations"][0]["baselines"][
                "r88_raw_tables"].update(annotation_error="different diagnostic")),
        )
        for label, mutate in changes:
            with self.subTest(label=label):
                report = self.report()
                mutate(report)
                with self.assertRaises(ValueError):
                    coordinator.summarize_result("tables", self.write_report(report))

    def test_prediction_bytes_cannot_change_after_freeze(self):
        report = self.report()
        path = self.write_report(report)
        coordinator.summarize_result("tables", path)
        for filename in ("inputs.jsonl", "outputs.jsonl", "prediction-freeze.json"):
            artifact = path.parent / filename
            original = artifact.read_bytes()
            try:
                artifact.write_bytes(original + b"{}\n")
                with self.subTest(filename=filename), self.assertRaises(ValueError):
                    coordinator.summarize_result("tables", path)
            finally:
                artifact.write_bytes(original)
        coordinator.summarize_result("tables", path)

    def test_frozen_inputs_reject_gold_even_with_rebound_hashes(self):
        report = self.report()
        path = self.write_report(report)
        inputs_path = path.parent / "inputs.jsonl"
        inputs_path.write_bytes(b'{"records": [{"gold_answer": 42}]}\n' +
                                b'{}\n')
        new_sha = sha256(inputs_path.read_bytes()).hexdigest()
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["inputs_sha256"] = new_sha
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["inputs_sha256"] = new_sha
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["inputs_sha256"] = new_sha
        report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Gold-bearing candidate input"):
            coordinator.summarize_result("tables", path)

    def test_table_input_source_identity_rejects_rebound_hashes(self):
        report = self.report()
        path = self.write_report(report)
        coordinator.summarize_result("tables", path)
        inputs_path = path.parent / "inputs.jsonl"
        inputs_path.write_bytes(b'{"question": "unexpected"}\n{}\n')
        new_sha = sha256(inputs_path.read_bytes()).hexdigest()
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["inputs_sha256"] = new_sha
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["inputs_sha256"] = new_sha
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["inputs_sha256"] = new_sha
        report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "table inputs differ from frozen axes bytes"):
            coordinator.summarize_result("tables", path)

    def test_text_transfer_wrapper_rejects_rebound_input_hashes(self):
        report = self.report("text-transfer")
        path = self.write_report(report, "text-transfer")
        coordinator.summarize_result("text-transfer", path)
        inputs_path = path.parent / "inputs.jsonl"
        frames = [json.loads(raw) for raw in inputs_path.read_bytes().splitlines()]
        frames[0]["tables"] = [{"forged": True}]
        inputs_path.write_bytes(b"".join(
            json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames))
        new_sha = sha256(inputs_path.read_bytes()).hexdigest()
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["inputs_sha256"] = new_sha
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["inputs_sha256"] = new_sha
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["inputs_sha256"] = new_sha
        report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "text-transfer input differs from frozen wrapper"):
            coordinator.summarize_result("text-transfer", path)

    def test_frozen_native_outputs_cannot_disagree_with_scored_selection(self):
        report = self.report()
        path = self.write_report(report)
        coordinator.summarize_result("tables", path)
        outputs_path = path.parent / "outputs.jsonl"
        frames = [json.loads(line) for line in outputs_path.read_text().splitlines()]
        frames[0]["candidates"] = []
        raw = b"".join(json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames)
        outputs_path.write_bytes(raw)
        new_hash = sha256(raw).hexdigest()
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["outputs_sha256"] = new_hash
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["outputs_sha256"] = new_hash
        report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Scored candidate"):
            coordinator.summarize_result("tables", path)

    def test_baseline_bytes_cannot_change_after_freeze(self):
        path = self.write_report(self.report())
        coordinator.summarize_result("tables", path)
        baseline_path = self.root / "target/synthetic-baseline.jsonl"
        original = baseline_path.read_bytes()
        try:
            baseline_path.write_bytes(original + b"{}\n")
            with self.assertRaisesRegex(ValueError, "frozen baseline output bytes changed"):
                coordinator.summarize_result("tables", path)
        finally:
            baseline_path.write_bytes(original)
        coordinator.summarize_result("tables", path)

    def test_baseline_replacement_between_hash_and_read_is_rejected(self):
        path = self.write_report(self.report())
        baseline_path = self.root / "target/synthetic-baseline.jsonl"
        original_sha = self.baseline_sha
        real_sha = coordinator.file_sha
        switched = False

        def replace_after_initial_digest(candidate):
            nonlocal switched
            checksum = real_sha(candidate)
            if candidate == baseline_path and not switched:
                self.assertEqual(checksum, original_sha)
                switched = True
                # The frames still decode to the same objects. A comparison
                # of selected/errors alone cannot observe this byte change.
                lines = baseline_path.read_bytes().splitlines()
                baseline_path.write_bytes(b"".join(line + b" \n" for line in lines))
            return checksum

        with patch.object(coordinator, "file_sha", side_effect=replace_after_initial_digest):
            with self.assertRaisesRegex(ValueError, "during scored reconciliation"):
                coordinator.summarize_result("tables", path)
        self.assertTrue(switched)

    def test_scored_baseline_selection_must_match_its_pinned_raw_frame(self):
        report = self.report()
        path = self.write_report(report)
        baseline_path = self.root / "target/synthetic-baseline.jsonl"
        frames = [json.loads(line) for line in baseline_path.read_text().splitlines()]
        frames[0]["candidates"] = [{"proposal": {"program": []}}]
        baseline_path.write_bytes(b"".join(
            json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames))
        rebound_sha = sha256(baseline_path.read_bytes()).hexdigest()
        coordinator.EXPECTED_BASELINE_OUTPUTS["tables"]["r88_raw_tables"] = (
            "target/synthetic-baseline.jsonl", rebound_sha)
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["baseline_outputs"]["target/synthetic-baseline.jsonl"] = rebound_sha
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        report["baseline_outputs"]["target/synthetic-baseline.jsonl"] = rebound_sha
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Scored baseline"):
            coordinator.summarize_result("tables", path)

    def test_paired_exact_output_flag_is_reconciled_with_raw_baseline(self):
        report = self.report()
        report["observations"][1]["paired"]["r88_raw_tables"]["outputs_exact"] = False
        report["paired"]["r88_raw_tables"]["outputs_exact"] = 0
        path = self.write_report(report)
        with self.assertRaisesRegex(ValueError, "Scored baseline"):
            coordinator.summarize_result("tables", path)

    def test_native_safety_flags_cannot_be_hidden_by_scored_zero_counts(self):
        report = self.report()
        path = self.write_report(report)
        outputs_path = path.parent / "outputs.jsonl"
        frames = [json.loads(line) for line in outputs_path.read_text().splitlines()]
        frames[0]["action_authorized"] = True
        raw = b"".join(
            json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames)
        outputs_path.write_bytes(raw)
        new_hash = sha256(raw).hexdigest()
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["outputs_sha256"] = new_hash
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["outputs_sha256"] = new_hash
        report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Scored candidate safety"):
            coordinator.summarize_result("tables", path)

    def test_unsafe_unselected_beam_candidate_cannot_be_hidden(self):
        report = self.report()
        path = self.write_report(report)
        outputs_path = path.parent / "outputs.jsonl"
        frames = [json.loads(line) for line in outputs_path.read_text().splitlines()]
        frames[0]["candidates"].append({
            "proposal": {"program": []},
            "replay": {"action_authorized": True, "semantic_verified": False},
        })
        raw = b"".join(
            json.dumps(frame, sort_keys=True).encode() + b"\n" for frame in frames)
        outputs_path.write_bytes(raw)
        prediction_path = path.parent / "prediction-freeze.json"
        prediction = json.loads(prediction_path.read_bytes())
        prediction["outputs_sha256"] = sha256(raw).hexdigest()
        prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
        report["outputs_sha256"] = prediction["outputs_sha256"]
        report["prediction_freeze_sha256"] = sha256(prediction_path.read_bytes()).hexdigest()
        path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "Scored candidate safety"):
            coordinator.summarize_result("tables", path)

    def test_prediction_freeze_refuses_failed_or_gold_informed_execution(self):
        path = self.write_report(self.report())
        prediction_path = path.parent / "prediction-freeze.json"
        original = prediction_path.read_bytes()
        for key, value in (("return_code", 1), ("labels_scored", True),
                           ("gold_sent_to_executable", True), ("planner_sha256", "forged")):
            with self.subTest(key=key):
                prediction = json.loads(original)
                prediction[key] = value
                prediction_path.write_bytes(json.dumps(prediction, sort_keys=True).encode() + b"\n")
                with self.assertRaises(ValueError):
                    coordinator.summarize_result("tables", path)
        prediction_path.write_bytes(original)

    def test_scored_report_must_bind_exact_frozen_model_build_and_baselines(self):
        mutations = (
            ("model", lambda report: report["model"]["planner"].update(sha256="forged")),
            ("build", lambda report: report["build_manifest"].update(sha256="forged")),
            ("baselines", lambda report: report.update(baseline_outputs={})),
            ("representation", lambda report: report.update(representation={"schema": "wrong"})),
        )
        for name, change in mutations:
            with self.subTest(name=name):
                report = self.report()
                path = self.write_report(report)
                change(report)
                path.write_bytes(json.dumps(report, sort_keys=True).encode() + b"\n")
                with self.assertRaisesRegex(ValueError, "model, build, or baselines"):
                    coordinator.summarize_result("tables", path)

    def test_inference_freeze_rejects_missing_planner_identity(self):
        path = self.write_report(self.report())
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["model"]["planner"].pop("sha256")
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "model, build, or baselines"):
            coordinator.summarize_result("tables", path)

    def test_inference_freeze_row_count_must_match_scored_rows(self):
        path = self.write_report(self.report())
        coordinator.summarize_result("tables", path)
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze["rows"] += 1
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        with self.assertRaises(ValueError):
            coordinator.summarize_result("tables", path)

    def test_scored_ids_must_match_frozen_input_inventory_in_order(self):
        path = self.write_report(self.report())
        coordinator.summarize_result("tables", path)
        inventory_path = path.parent / "inventory.json"
        original = json.loads(inventory_path.read_bytes())
        for change in (
                lambda value: value["ids"].reverse(),
                lambda value: value["ids"].__setitem__(0, "substituted-id"),
                lambda value: value["source_data"].update(sha256="forged-data-hash"),
                lambda value: value["frozen_input_source"].update(path="target/other-inputs.jsonl"),
                lambda value: value.update(text_wrapper_change="unexpected-wrapper"),
                lambda value: value.update(source_records_and_questions_unchanged=False),
                lambda value: value.update(input_bytes_unchanged=False)):
            with self.subTest(change=change):
                inventory = deepcopy(original)
                change(inventory)
                inventory_path.write_bytes(
                    json.dumps(inventory, sort_keys=True).encode() + b"\n")
                with self.assertRaisesRegex(ValueError, "input inventory changed"):
                    coordinator.summarize_result("tables", path)

    def test_inventory_hash_must_be_frozen_before_scoring(self):
        path = self.write_report(self.report())
        coordinator.summarize_result("tables", path)
        freeze_path = path.parent / "freeze.json"
        freeze = json.loads(freeze_path.read_bytes())
        freeze.pop("inventory_sha256")
        freeze_path.write_bytes(json.dumps(freeze, sort_keys=True).encode() + b"\n")
        with self.assertRaisesRegex(ValueError, "input inventory changed"):
            coordinator.summarize_result("tables", path)


class OwnedProcessTests(SyntheticRepository):
    def test_supervisor_exit_code_is_not_used_as_command_result(self):
        process = object.__new__(coordinator.OwnedProcess)
        process._close_lock = threading.Lock()
        process._condition = threading.Condition()
        process._closed = process._closing = process._worker_reaped = False
        process._cleanup_failure = process._failure = process._returncode = None
        process._reader = process._status_stream = process._job = None
        process._status_write = process._status_read = None
        process.command = ["synthetic-unreported-command"]
        seen_waits = []

        class FakeHandle:
            def Close(self):
                pass

        class FakeSupervisor:
            stdin = None
            _handle = FakeHandle()

            def wait(self, timeout=None):
                seen_waits.append(timeout)
                return 125  # Supervisor cancellation, NOT command exit.

        process._process = FakeSupervisor()
        with patch.object(process, "_stop_posix",
                          side_effect=lambda deadline: process._reap_worker(deadline)):
            with patch.object(process, "_stop_windows",
                              side_effect=lambda deadline: process._reap_worker(deadline)):
                process.close()

        self.assertEqual(len(seen_waits), 1)
        self.assertTrue(process._worker_reaped)
        self.assertTrue(process._closed)
        self.assertIsNone(process._returncode)
        with self.assertRaisesRegex(RuntimeError, "closed without reporting"):
            process.poll()
        with self.assertRaisesRegex(RuntimeError, "closed without reporting"):
            process.wait(timeout=0)

    def test_protocol_corruption_during_close_is_not_hidden_by_exit_code(self):
        for name, frames, should_fail in (
                ("corrupt-after-exit",
                 b'{"event":"started"}\n{"event":"exited","returncode":0}\n[]\n', True),
                ("normal-eof-after-exit",
                 b'{"event":"started"}\n{"event":"exited","returncode":0}\n', False)):
            with self.subTest(case=name):
                process = object.__new__(coordinator.OwnedProcess)
                process._condition = threading.Condition()
                process._status_stream = BytesIO(frames)
                process._closing = True
                process._closed = True
                process._cleanup_failure = None
                process._started = False
                process._returncode = None
                process._failure = None
                process._cleanup_failure = None
                process._closed = False
                process.command = ["synthetic-supervisor"]
                process._read_control()
                if should_fail:
                    self.assertIsNotNone(process._failure)
                    with self.assertRaisesRegex(RuntimeError, "Owned supervisor ended"):
                        process.poll()
                    with self.assertRaisesRegex(RuntimeError, "Owned supervisor ended"):
                        process.wait(timeout=0)
                else:
                    self.assertIsNone(process._failure)
                    self.assertEqual(process.poll(), 0)
                    self.assertEqual(process.wait(timeout=0), 0)

    def test_original_supervisor_failure_survives_successful_close(self):
        process = object.__new__(coordinator.OwnedProcess)
        process._close_lock = threading.Lock()
        process._condition = threading.Condition()
        process._closed = process._closing = False
        process._cleanup_failure = None
        process._failure = "Owned supervisor: synthetic command launch rejected"
        # A supervisor's own zero exit code must not replace its protocol
        # failure, either before or after process-tree cleanup.
        process._returncode = 0
        process._process = process._reader = process._status_stream = None
        process._status_write = process._status_read = None
        process.command = ["synthetic-supervisor"]

        with patch.object(process, "_stop_posix"):
            with patch.object(process, "_stop_windows"):
                with self.assertRaisesRegex(RuntimeError, "synthetic command launch rejected"):
                    process.poll()
                process.close()

        self.assertTrue(process._closing)
        self.assertTrue(process._closed)
        self.assertIsNone(process._cleanup_failure)
        with self.assertRaisesRegex(RuntimeError, "synthetic command launch rejected"):
            process.poll()
        with self.assertRaisesRegex(RuntimeError, "synthetic command launch rejected"):
            process.wait(timeout=0)

    def test_failed_close_is_observable_and_retry_can_complete(self):
        process = object.__new__(coordinator.OwnedProcess)
        process._close_lock = threading.Lock()
        process._condition = threading.Condition()
        process._closed = process._closing = False
        process._cleanup_failure = process._failure = process._returncode = None
        process._process = process._reader = process._status_stream = None
        process._status_write = process._status_read = None
        process.command = ["synthetic-supervisor"]
        failure = TimeoutError("synthetic owned-tree cleanup timeout")
        attempts = []

        def stop(deadline):
            attempts.append(True)
            if len(attempts) == 1:
                raise failure

        with patch.object(process, "_stop_posix", side_effect=stop):
            with patch.object(process, "_stop_windows", side_effect=stop):
                with self.assertRaises(TimeoutError) as caught:
                    process.close()
                self.assertIs(caught.exception, failure)
                self.assertFalse(process._closed)
                self.assertIs(process._cleanup_failure, failure)
                with self.assertRaisesRegex(RuntimeError, "cleanup not verified") as polled:
                    process.poll()
                self.assertIs(polled.exception.__cause__, failure)
                with self.assertRaisesRegex(RuntimeError, "cleanup not verified") as waited:
                    process.wait(timeout=0)
                self.assertIs(waited.exception.__cause__, failure)
                process.close()
                process.close()

        self.assertEqual(len(attempts), 2)
        self.assertTrue(process._closed)
        self.assertIsNone(process._cleanup_failure)
        with self.assertRaisesRegex(RuntimeError, "closed without reporting"):
            process.poll()
        with self.assertRaisesRegex(RuntimeError, "closed without reporting"):
            process.wait(timeout=0)

    def test_waiter_is_released_if_owner_closes_without_command_result(self):
        process = object.__new__(coordinator.OwnedProcess)
        process._close_lock = threading.Lock()
        process._condition = threading.Condition()
        process._closed = process._closing = False
        process._cleanup_failure = process._failure = process._returncode = None
        process._process = process._reader = process._status_stream = None
        process._status_write = process._status_read = None
        process.command = ["synthetic-supervisor"]
        started = threading.Event()
        finished = threading.Event()
        observed = []

        def wait_for_result():
            started.set()
            try:
                process.wait()
            except BaseException as error:
                observed.append(error)
            finally:
                finished.set()

        waiter = threading.Thread(target=wait_for_result, daemon=True)
        waiter.start()
        self.assertTrue(started.wait(1))
        with patch.object(process, "_stop_posix"):
            with patch.object(process, "_stop_windows"):
                process.close()
        self.assertTrue(finished.wait(1), "wait() remained blocked after verified close")
        waiter.join(timeout=1)
        self.assertFalse(waiter.is_alive())
        self.assertEqual(len(observed), 1)
        self.assertIsInstance(observed[0], RuntimeError)
        self.assertIn("closed without reporting", str(observed[0]))

    def test_malformed_supervisor_frames_fail_closed_and_notify_waiters(self):
        cases = (
            ("array", b'[]\n'),
            ("null", b'null\n'),
            ("exit-before-start", b'{"event":"exited","returncode":0}\n'),
            ("boolean-exit", b'{"event":"started"}\n{"event":"exited","returncode":true}\n'),
            ("string-exit", b'{"event":"started"}\n{"event":"exited","returncode":"0"}\n'),
            ("duplicate-start", b'{"event":"started"}\n{"event":"started"}\n'),
        )
        for name, frames in cases:
            with self.subTest(frame=name):
                process = object.__new__(coordinator.OwnedProcess)
                process._condition = threading.Condition()
                process._status_stream = BytesIO(frames)
                process._closing = False
                process._started = False
                process._returncode = None
                process._failure = None
                process._cleanup_failure = None
                process._closed = False
                process.command = ["synthetic-supervisor"]
                process._read_control()
                self.assertIsNotNone(process._failure)
                self.assertIsNone(process._returncode)
                with self.assertRaisesRegex(RuntimeError, "Owned supervisor ended"):
                    process.poll()
                with self.assertRaisesRegex(RuntimeError, "Owned supervisor ended"):
                    process.wait(timeout=0)

    def test_supervisor_error_cannot_be_overwritten_by_later_exit(self):
        cases = (
            ("error-then-exit",
             b'{"event":"started"}\n{"event":"error","message":"synthetic launch failed"}\n'
             b'{"event":"exited","returncode":0}\n'),
            ("exit-then-error",
             b'{"event":"started"}\n{"event":"exited","returncode":0}\n'
             b'{"event":"error","message":"late failure"}\n'),
            ("duplicate-exit",
             b'{"event":"started"}\n{"event":"exited","returncode":0}\n'
             b'{"event":"exited","returncode":0}\n'),
        )
        for name, frames in cases:
            with self.subTest(frame=name):
                process = object.__new__(coordinator.OwnedProcess)
                process._condition = threading.Condition()
                process._status_stream = BytesIO(frames)
                process._closing = False
                process._started = False
                process._returncode = None
                process._failure = None
                process._cleanup_failure = None
                process._closed = False
                process.command = ["synthetic-supervisor"]
                process._read_control()
                self.assertIsNotNone(process._failure)
                with self.assertRaises(RuntimeError):
                    process.poll()
                with self.assertRaises(RuntimeError):
                    process.wait(timeout=0)
                if name == "error-then-exit":
                    self.assertIsNone(process._returncode)
                    self.assertIn("synthetic launch failed", process._failure)

    def test_startup_and_cleanup_failures_preserve_original_exception(self):
        startup_error = RuntimeError("synthetic supervisor startup failure")
        cleanup_error = OSError("synthetic emergency cleanup failure")
        with patch("v9_9_3_owned_process_round92._WindowsJob",
                   return_value=object()):
            with patch("v9_9_3_owned_process_round92.os.pipe",
                       side_effect=startup_error):
                with patch.object(coordinator.OwnedProcess, "close",
                                  side_effect=cleanup_error):
                    with self.assertRaises(RuntimeError) as caught:
                        coordinator.OwnedProcess(
                            python_command("print('must not launch')"),
                            cwd=self.root, stdout=subprocess.DEVNULL,
                            stderr=subprocess.STDOUT)
        self.assertIs(caught.exception, startup_error)
        self.assertIs(caught.exception.__cause__, cleanup_error)

    def test_windows_cleanup_waits_for_job_exit_before_direct_worker_fallback(self):
        process = object.__new__(coordinator.OwnedProcess)
        events = []

        class FakeJob:
            def terminate(self):
                events.append("job-terminate")

            def active(self):
                return 0

            def close_handle(self):
                events.append("job-close")

        class FakeWorker:
            def terminate(self):
                events.append("worker-terminate")

        process._job = FakeJob()
        process._process = FakeWorker()
        process._worker_reaped = False
        attempts = 0

        def reap(deadline):
            nonlocal attempts
            attempts += 1
            events.append("worker-wait")
            if attempts == 1:
                raise TimeoutError("synthetic worker did not leave job")
            process._worker_reaped = True

        with patch.object(process, "_reap_worker", side_effect=reap):
            process._stop_windows(time.monotonic() + 3)

        self.assertEqual(events, [
            "job-terminate", "worker-wait", "worker-terminate",
            "worker-wait", "job-terminate", "job-close",
        ])

    def test_windows_cleanup_accepts_worker_exit_racing_direct_termination(self):
        process = object.__new__(coordinator.OwnedProcess)
        events = []

        class FakeJob:
            def terminate(self):
                events.append("job-terminate")

            def active(self):
                return 0

            def close_handle(self):
                events.append("job-close")

        class FakeWorker:
            def terminate(self):
                events.append("worker-terminate")
                raise OSError("synthetic already-exited process")

            def poll(self):
                events.append("worker-poll")
                return 0

        process._job = FakeJob()
        process._process = FakeWorker()
        process._worker_reaped = False
        attempts = 0

        def reap(deadline):
            nonlocal attempts
            attempts += 1
            events.append("worker-wait")
            if attempts == 1:
                raise TimeoutError("synthetic wait boundary")
            process._worker_reaped = True

        with patch.object(process, "_reap_worker", side_effect=reap):
            process._stop_windows(time.monotonic() + 3)

        self.assertEqual(events, [
            "job-terminate", "worker-wait", "worker-terminate",
            "worker-poll", "worker-wait", "job-terminate", "job-close",
        ])

    def test_windows_cleanup_keeps_job_open_when_worker_remains_alive(self):
        process = object.__new__(coordinator.OwnedProcess)
        events = []

        class FakeJob:
            def terminate(self):
                events.append("job-terminate")

            def active(self):
                events.append("job-active")
                return 1

            def close_handle(self):
                events.append("job-close")

        class FakeWorker:
            def terminate(self):
                events.append("worker-terminate")
                raise OSError("synthetic termination failure")

            def poll(self):
                events.append("worker-poll")
                return None

        process._job = FakeJob()
        process._process = FakeWorker()
        process._worker_reaped = False
        attempts = 0

        def reap(deadline):
            nonlocal attempts
            attempts += 1
            events.append("worker-wait")
            if attempts == 1:
                raise TimeoutError("synthetic grace timeout")
            raise AssertionError("must not wait after unconfirmed termination")

        with patch.object(process, "_reap_worker", side_effect=reap):
            with self.assertRaisesRegex(OSError, "synthetic termination failure"):
                process._stop_windows(time.monotonic() + 3)

        self.assertEqual(events, [
            "job-terminate", "worker-wait", "worker-terminate", "worker-poll",
        ])

    def test_windows_cleanup_keeps_job_open_when_descendant_remains_active(self):
        process = object.__new__(coordinator.OwnedProcess)
        events = []

        class FakeJob:
            def terminate(self):
                events.append("job-terminate")

            def active(self):
                events.append("job-active")
                return 1

            def close_handle(self):
                events.append("job-close")

        class FakeWorker:
            pass

        process._job = FakeJob()
        process._process = FakeWorker()
        process._worker_reaped = False

        def reap(deadline):
            events.append("worker-wait")
            process._worker_reaped = True

        with patch.object(process, "_reap_worker", side_effect=reap):
            with self.assertRaisesRegex(TimeoutError, "still has active processes"):
                process._stop_windows(time.monotonic() + 0.03)

        self.assertTrue(process._worker_reaped)
        self.assertIn("job-active", events)
        self.assertNotIn("job-close", events)

    def test_wait_returns_command_result_with_direct_state_read(self):
        output = self.output()
        command = python_command("import sys; print('completed', flush=True); sys.exit(7)")
        process = self.owned(command, output / "short.log")
        self.assertEqual(process.wait(timeout=3), 7)
        self.assertEqual(process.poll(), 7)
        self.assertEqual(process.wait(timeout=0), 7)
        process.close()
        self.assertIn(b"completed", (output / "short.log").read_bytes())

    def test_wait_timeout_does_not_cancel_owned_command(self):
        output = self.output()
        process = self.owned(
            python_command("import time; time.sleep(3)"), output / "timeout.log")
        with self.assertRaises(subprocess.TimeoutExpired):
            process.wait(timeout=0.02)
        self.assertIsNone(process.poll())
        process.close()

    def test_close_stops_descendant_after_direct_leader_has_exited(self):
        output = self.output()
        marker, log = output / "heartbeat", output / "child.log"
        process = self.owned(python_command(LEADER, HEARTBEAT, marker, "exit"), log)
        self.assertEqual(process.wait(timeout=3), 0)
        self.assertEqual(process.poll(), 0)
        self.assert_heartbeat_active(marker)
        process.close()
        process.close()
        self.assert_heartbeat_stopped(marker)
        self.assertIn(b"leader-started", log.read_bytes())
        self.assertIn(b"descendant-started", log.read_bytes())

    def test_close_terminates_live_owned_tree_and_preserves_unrelated_process(self):
        output = self.output()
        unrelated_marker = output / "unrelated-heartbeat"
        unrelated = self.unrelated(unrelated_marker)
        marker = output / "owned-heartbeat"
        process = self.owned(python_command(LEADER, HEARTBEAT, marker, "wait"), output / "child.log")
        self.assert_heartbeat_active(marker)
        self.assert_heartbeat_active(unrelated_marker)
        with self.assertRaises(subprocess.TimeoutExpired):
            process.wait(timeout=0.02)
        process.close()
        self.assert_heartbeat_stopped(marker)
        self.assertIsNone(unrelated.poll())
        self.assert_heartbeat_active(unrelated_marker)


class StageLifecycleTests(SyntheticRepository):
    def test_single_stage_log_close_failure_records_failed_status(self):
        output = self.output()
        original_open = Path.open
        closed_processes = []
        log_path = output / "close-failed.log"
        command = python_command("print('synthetic stage')")

        class FailingLog:
            def __init__(self, stream):
                self.stream = stream

            def __enter__(self):
                return self

            def __exit__(self, exc_type, exc_value, traceback):
                self.stream.close()
                raise OSError("synthetic single-stage log close failure")

            def __getattr__(self, name):
                return getattr(self.stream, name)

        def open_log(path, *args, **kwargs):
            stream = original_open(path, *args, **kwargs)
            if path == log_path and args and args[0] == "xb":
                return FailingLog(stream)
            return stream

        class FakeProcess:
            def __init__(self, *args, **kwargs):
                pass

            def wait(self, timeout=None):
                return 0

            def close(self):
                closed_processes.append(True)

        with patch.object(Path, "open", autospec=True, side_effect=open_log):
            with patch.object(coordinator, "OwnedProcess", FakeProcess):
                with self.assertRaisesRegex(OSError, "single-stage log close failure"):
                    coordinator.run_one(
                        command, output, "close-failed", coordinator.source_hashes())

        self.assertEqual(closed_processes, [True])
        self.assertTrue(log_path.exists())
        self.assertFalse((output / "close-failed-run.json").exists())
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["phase"], "close-failed")
        self.assertEqual(checkpoint["status"], "failed")
        self.assertTrue(checkpoint["not_a_successful_measurement"])
        self.assertEqual(checkpoint["error_type"], "OSError")
        self.assertEqual(checkpoint["message"], "synthetic single-stage log close failure")

    def test_existing_run_record_blocks_finalization_without_overwrite(self):
        output = self.output()
        record = output / "collision-run.json"
        original = b'{"immutable":"previous evidence"}\n'
        record.write_bytes(original)
        command = python_command("print('stage completed before record collision', flush=True)")
        with self.assertRaises(FileExistsError):
            coordinator.run_one(command, output, "collision", coordinator.source_hashes())
        self.assertEqual(record.read_bytes(), original)
        self.assertIn(b"stage completed before record collision", (output / "collision.log").read_bytes())
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["phase"], "collision")
        self.assertEqual(progress["status"], "failed")
        self.assertEqual(progress["return_code"], 0)
        self.assertEqual(progress["error_type"], "FileExistsError")
        self.assertTrue(progress["not_a_successful_measurement"])

    def test_invalid_stage_names_fail_before_creating_artifacts(self):
        output = self.output()
        command = python_command("print('must-not-run')")
        original = (output / "sentinel.txt")
        original.write_bytes(b"preserved")
        for name in ("../escape", "nested/child", "nested\\child", "..",
                     "a b", "", "UPPER", "unicode-ação", 123):
            with self.subTest(name=name):
                with self.assertRaisesRegex(ValueError, "Invalid stage name"):
                    coordinator.run_one(
                        command, output, name, coordinator.source_hashes())
                with self.assertRaisesRegex(ValueError, "Invalid stage name"):
                    coordinator.run_comparisons(
                        [(name, command)], output, coordinator.source_hashes())
        self.assertEqual(original.read_bytes(), b"preserved")
        self.assertEqual(sorted(path.name for path in output.iterdir()), ["sentinel.txt"])

    def test_supervisor_startup_failure_is_recorded_without_a_run_result(self):
        output = self.output()
        command = python_command("print('must-not-run')")
        with patch.object(coordinator, "OwnedProcess",
                          side_effect=RuntimeError("synthetic startup failure")):
            with self.assertRaisesRegex(RuntimeError, "synthetic startup failure"):
                coordinator.run_one(command, output, "startup", coordinator.source_hashes())
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["phase"], "startup")
        self.assertEqual(progress["status"], "failed")
        self.assertEqual(progress["error_type"], "RuntimeError")
        self.assertEqual(progress["command"], command)
        self.assertEqual(progress["log"], "target/run/startup.log")
        self.assertTrue(progress["not_a_successful_measurement"])
        self.assertTrue((output / "startup.log").is_file())
        self.assertFalse((output / "startup-run.json").exists())

    def test_comparison_manifest_uses_declared_order_not_completion_order(self):
        output = self.output()
        # This record is created only after the coordinator observes and
        # collects the second process. A child-created marker does not prove
        # its process exited before the first.
        marker = output / "second-run.json"
        first = python_command("""
from pathlib import Path
import sys
import time
marker = Path(sys.argv[1])
deadline = time.monotonic() + 10
while not marker.exists():
    if time.monotonic() >= deadline:
        raise RuntimeError("Coordinator never collected the second comparison")
    time.sleep(0.005)
print("first-finished-later", flush=True)
""", marker)
        second = python_command("print('second-finished-first', flush=True)")
        result = coordinator.run_comparisons(
            [("first", first), ("second", second)],
            output, coordinator.source_hashes())
        self.assertEqual([item["phase"] for item in result], ["first", "second"])
        self.assertTrue(all(item["return_code"] == 0 for item in result))
        for item in result:
            self.assertEqual(item["log_sha256"],
                             sha256((self.root / item["log"]).read_bytes()).hexdigest())
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["status"], "completed")
        self.assertEqual(progress["completed"], ["first", "second"])
        self.assertTrue(progress["cleanup_verified"])
        self.assertFalse(progress["not_a_successful_measurement"])
        self.assertFalse((output / "comparison-interruptions.json").exists())

    def test_duplicate_comparison_names_fail_before_any_launch(self):
        output = self.output()
        command = python_command("print('should not execute')")
        with self.assertRaisesRegex(ValueError, "unique"):
            coordinator.run_comparisons(
                [("same", command), ("same", command)],
                output, coordinator.source_hashes())
        self.assertFalse((output / "same.log").exists())

    def test_existing_later_comparison_artifact_prevents_any_launch(self):
        command = python_command("print('must-not-launch', flush=True)")
        for suffix in (".log", "-run.json"):
            with self.subTest(suffix=suffix):
                output = self.output("collision-" + suffix.replace(".", "").replace("-", ""))
                original = b"frozen previous evidence\n"
                collision = output / ("second" + suffix)
                collision.write_bytes(original)
                with self.assertRaisesRegex(FileExistsError, "artifact already exists"):
                    coordinator.run_comparisons(
                        [("first", command), ("second", command)],
                        output, coordinator.source_hashes())
                self.assertEqual(collision.read_bytes(), original)
                self.assertEqual([path.name for path in output.iterdir()], [collision.name])

    def test_existing_interruption_record_prevents_any_launch(self):
        output = self.output()
        interruption = output / "comparison-interruptions.json"
        original = b'{"frozen":"prior interruption evidence"}\n'
        interruption.write_bytes(original)
        command = python_command("print('must-not-launch', flush=True)")
        with self.assertRaisesRegex(FileExistsError, "interruption artifact already exists"):
            coordinator.run_comparisons(
                [("first", command), ("second", command)],
                output, coordinator.source_hashes())
        self.assertEqual(interruption.read_bytes(), original)
        self.assertEqual([path.name for path in output.iterdir()], [interruption.name])

    def test_interruption_record_race_still_writes_failed_status(self):
        output = self.output()
        original_write_json = coordinator.write_json
        record = output / "comparison-interruptions.json"
        previous = b'{"immutable":"concurrent owner"}\n'

        def claim_record_before_write(path, value):
            if path == record:
                record.write_bytes(previous)
            return original_write_json(path, value)

        command = python_command("print('must-not-run', flush=True)")
        with patch.object(coordinator, "OwnedProcess",
                          side_effect=RuntimeError("synthetic process startup failure")):
            with patch.object(coordinator, "write_json",
                              side_effect=claim_record_before_write):
                with self.assertRaises(FileExistsError):
                    coordinator.run_comparisons(
                        [("first", command)], output, coordinator.source_hashes())
        self.assertEqual(record.read_bytes(), previous)
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["phase"], "native_comparisons")
        self.assertEqual(progress["status"], "failed")
        self.assertEqual(progress["completed"], [])
        self.assertTrue(progress["cleanup_verified"])
        self.assertTrue(progress["not_a_successful_measurement"])

    def test_process_startup_failure_is_listed_with_its_frozen_log(self):
        output = self.output()
        command = python_command("print('must-not-run', flush=True)")
        with patch.object(coordinator, "OwnedProcess",
                          side_effect=RuntimeError("synthetic process startup failure")):
            with self.assertRaisesRegex(RuntimeError, "synthetic process startup failure"):
                coordinator.run_comparisons(
                    [("cannot-start", command)], output, coordinator.source_hashes())
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interruption["completed"], [])
        self.assertEqual(len(interruption["interrupted_or_uncollected"]), 1)
        attempt = interruption["interrupted_or_uncollected"][0]
        self.assertEqual(attempt["phase"], "cannot-start")
        self.assertEqual(attempt["status"], "startup_failed")
        self.assertEqual(attempt["command"], command)
        self.assertEqual(attempt["return_code"], None)
        self.assertFalse(attempt["completed_run"])
        self.assertEqual(attempt["log_sha256"],
                         sha256((output / "cannot-start.log").read_bytes()).hexdigest())
        self.assertTrue(interruption["not_a_successful_measurement"])
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic process startup failure")
        status = json.loads((output / "status.json").read_bytes())
        self.assertEqual(status["status"], "failed")
        self.assertEqual(status["interrupted_or_uncollected"], ["cannot-start"])
        self.assertTrue(status["not_a_successful_measurement"])
        self.assertEqual(status["error_type"], "RuntimeError")
        self.assertEqual(status["message"], "synthetic process startup failure")

    def test_unreadable_startup_log_preserves_original_failure_manifest(self):
        output = self.output()
        log = output / "unreadable-startup.log"
        real_file_sha = coordinator.file_sha

        def missing_partial_log(path):
            if path == log:
                raise OSError("synthetic log read denied")
            return real_file_sha(path)

        with patch.object(coordinator, "OwnedProcess",
                          side_effect=RuntimeError("synthetic launch rejected")):
            with patch.object(coordinator, "file_sha",
                              side_effect=missing_partial_log):
                with self.assertRaisesRegex(RuntimeError, "synthetic launch rejected"):
                    coordinator.run_comparisons(
                        [("unreadable-startup", python_command("print('not launched')"))],
                        output, coordinator.source_hashes())

        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic launch rejected")
        self.assertTrue(interruption["not_a_successful_measurement"])
        self.assertEqual(len(interruption["interrupted_or_uncollected"]), 1)
        partial = interruption["interrupted_or_uncollected"][0]
        self.assertIsNone(partial["log_sha256"])
        self.assertIn("synthetic log read denied", partial["log_validation_error"])
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertEqual(checkpoint["message"], "synthetic launch rejected")

    def test_partial_log_hash_interrupt_preserves_primary_comparison_failure(self):
        output = self.output("hash-interrupt")
        command = python_command("print('not launched')")
        log = output / "interrupted.log"
        original_file_sha = coordinator.file_sha
        closed_processes = []

        def interrupted_hash(path):
            if path == log:
                raise KeyboardInterrupt("synthetic diagnostic hash interruption")
            return original_file_sha(path)

        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.command = command

            def poll(self):
                raise RuntimeError("synthetic primary comparison failure")

            def close(self):
                closed_processes.append(self.command)

        with patch.object(coordinator, "OwnedProcess", FakeProcess):
            with patch.object(coordinator, "file_sha", side_effect=interrupted_hash):
                with self.assertRaisesRegex(RuntimeError, "synthetic primary comparison failure"):
                    coordinator.run_comparisons(
                        [("interrupted", command)], output, coordinator.source_hashes())

        self.assertEqual(closed_processes, [command])
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic primary comparison failure")
        self.assertTrue(interruption["not_a_successful_measurement"])
        self.assertTrue(interruption["cleanup_verified"])
        self.assertEqual(len(interruption["interrupted_or_uncollected"]), 1)
        partial = interruption["interrupted_or_uncollected"][0]
        self.assertIsNone(partial["log_sha256"])
        self.assertIn("KeyboardInterrupt: synthetic diagnostic hash interruption",
                      partial["log_validation_error"])
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertEqual(checkpoint["message"], "synthetic primary comparison failure")
        self.assertTrue(checkpoint["not_a_successful_measurement"])
        self.assertFalse((output / "interrupted-run.json").exists())

    def test_startup_log_close_failure_still_cleans_earlier_processes(self):
        output = self.output()
        original_open = Path.open
        closed_processes = []
        commands = [
            ("first", python_command("print('first')")),
            ("second", python_command("print('second')")),
        ]

        class FailedStartupLog:
            def __init__(self, stream):
                self.stream = stream

            @property
            def closed(self):
                return self.stream.closed

            def close(self):
                self.stream.close()
                raise OSError("synthetic startup log close failure")

            def __getattr__(self, name):
                return getattr(self.stream, name)

        def open_log(path, *args, **kwargs):
            stream = original_open(path, *args, **kwargs)
            if path == output / "second.log" and args and args[0] == "xb":
                return FailedStartupLog(stream)
            return stream

        class FakeProcess:
            def __init__(self, command, **kwargs):
                if command == commands[1][1]:
                    raise RuntimeError("synthetic second startup failure")
                self.command = command

            def close(self):
                closed_processes.append(self.command)

        with patch.object(Path, "open", autospec=True, side_effect=open_log):
            with patch.object(coordinator, "OwnedProcess", FakeProcess):
                with self.assertRaisesRegex(RuntimeError, "synthetic second startup failure"):
                    coordinator.run_comparisons(
                        commands, output, coordinator.source_hashes())

        self.assertEqual(closed_processes, [commands[0][1]])
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic second startup failure")
        self.assertFalse(interruption["cleanup_verified"])
        self.assertIn("synthetic startup log close failure",
                      interruption["cleanup_errors"][0]["message"])
        self.assertTrue(interruption["not_a_successful_measurement"])
        failed = interruption["interrupted_or_uncollected"]
        self.assertEqual([item["phase"] for item in failed], ["second", "first"])
        self.assertEqual(failed[0]["status"], "startup_failed")
        self.assertIn("synthetic startup log close failure", failed[0]["log_close_error"])
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertFalse(checkpoint["cleanup_verified"])
        self.assertEqual(checkpoint["message"], "synthetic second startup failure")

    def test_log_open_failure_is_inventoried_and_cleans_prior_process(self):
        output = self.output()
        original_open = Path.open
        closed_processes = []
        commands = [
            ("first", python_command("print('first')")),
            ("second", python_command("print('second')")),
        ]

        def open_log(path, *args, **kwargs):
            if path == output / "second.log" and args and args[0] == "xb":
                raise PermissionError("synthetic second log open denied")
            return original_open(path, *args, **kwargs)

        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.command = command

            def close(self):
                closed_processes.append(self.command)

        with patch.object(Path, "open", autospec=True, side_effect=open_log):
            with patch.object(coordinator, "OwnedProcess", FakeProcess):
                with self.assertRaisesRegex(PermissionError, "second log open denied"):
                    coordinator.run_comparisons(
                        commands, output, coordinator.source_hashes())

        self.assertEqual(closed_processes, [commands[0][1]])
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interruption["error_type"], "PermissionError")
        self.assertEqual(interruption["message"], "synthetic second log open denied")
        self.assertTrue(interruption["cleanup_verified"])
        self.assertTrue(interruption["not_a_successful_measurement"])
        entries = interruption["interrupted_or_uncollected"]
        self.assertEqual([item["phase"] for item in entries], ["second", "first"])
        self.assertEqual(entries[0]["status"], "startup_failed")
        self.assertIsNone(entries[0]["log_sha256"])
        self.assertIn("second log open denied", entries[0]["log_validation_error"])
        self.assertFalse((output / "second.log").exists())
        self.assertEqual(entries[1]["log_sha256"],
                         sha256((output / "first.log").read_bytes()).hexdigest())
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertEqual(checkpoint["message"], "synthetic second log open denied")

    def test_log_close_failure_does_not_skip_other_process_cleanup(self):
        output = self.output()
        original_open = Path.open
        closed_processes = []

        class FailingLogClose:
            def __init__(self, stream):
                self.stream = stream

            @property
            def closed(self):
                return self.stream.closed

            def close(self):
                self.stream.close()
                raise OSError("synthetic first log close failure")

            def __getattr__(self, name):
                return getattr(self.stream, name)

        def open_log(path, *args, **kwargs):
            stream = original_open(path, *args, **kwargs)
            if path == output / "first.log" and args and args[0] == "xb":
                return FailingLogClose(stream)
            return stream

        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.command = command

            def poll(self):
                raise RuntimeError("synthetic original poll failure")

            def close(self):
                closed_processes.append(self.command)

        commands = [
            ("first", python_command("print('first')")),
            ("second", python_command("print('second')")),
        ]
        with patch.object(Path, "open", autospec=True, side_effect=open_log):
            with patch.object(coordinator, "OwnedProcess", FakeProcess):
                with self.assertRaisesRegex(RuntimeError, "synthetic original poll failure"):
                    coordinator.run_comparisons(
                        commands, output, coordinator.source_hashes())

        self.assertEqual(closed_processes, [command for _, command in commands])
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertFalse(interruption["cleanup_verified"])
        self.assertTrue(interruption["not_a_successful_measurement"])
        self.assertEqual(interruption["cleanup_errors"][0]["error_type"], "OSError")
        self.assertIn("synthetic first log close failure",
                      interruption["cleanup_errors"][0]["message"])
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic original poll failure")
        self.assertEqual(
            [item["phase"] for item in interruption["interrupted_or_uncollected"]],
            ["first", "second"])
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertFalse(checkpoint["cleanup_verified"])
        self.assertEqual(checkpoint["message"], "synthetic original poll failure")
        self.assertEqual(checkpoint["cleanup_errors"], interruption["cleanup_errors"])

    def test_log_closed_property_failure_preserves_batch_error_and_cleans_all(self):
        output = self.output()
        original_open = Path.open
        closed_processes = []
        closed_log = []
        jobs = [
            ("first", python_command("print('first')")),
            ("second", python_command("print('second')")),
        ]

        class BrokenLog:
            def __init__(self, stream):
                self.stream = stream

            @property
            def closed(self):
                raise OSError("synthetic log closed property failure")

            def close(self):
                self.stream.close()
                closed_log.append(self.stream.closed)

            def __getattr__(self, name):
                return getattr(self.stream, name)

        def open_log(path, *args, **kwargs):
            stream = original_open(path, *args, **kwargs)
            if path == output / "first.log" and args and args[0] == "xb":
                return BrokenLog(stream)
            return stream

        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.command = command

            def poll(self):
                raise RuntimeError("synthetic primary comparison failure")

            def close(self):
                closed_processes.append(self.command)

        with patch.object(Path, "open", autospec=True, side_effect=open_log):
            with patch.object(coordinator, "OwnedProcess", FakeProcess):
                with self.assertRaisesRegex(
                        RuntimeError, "synthetic primary comparison failure"):
                    coordinator.run_comparisons(jobs, output, coordinator.source_hashes())

        self.assertEqual(closed_processes, [command for _, command in jobs])
        self.assertEqual(closed_log, [True])
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic primary comparison failure")
        self.assertFalse(interruption["cleanup_verified"])
        self.assertEqual(interruption["cleanup_errors"], [{
            "error_type": "OSError", "message": "synthetic log closed property failure",
        }])
        self.assertEqual(
            [item["phase"] for item in interruption["interrupted_or_uncollected"]],
            ["first", "second"])
        self.assertTrue(all(
            item["log_sha256"] == sha256((self.root / item["log"]).read_bytes()).hexdigest()
            for item in interruption["interrupted_or_uncollected"]))
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertEqual(checkpoint["message"], "synthetic primary comparison failure")
        self.assertFalse(checkpoint["cleanup_verified"])
        self.assertEqual(checkpoint["cleanup_errors"], interruption["cleanup_errors"])
        self.assertFalse((output / "first-run.json").exists())
        self.assertFalse((output / "second-run.json").exists())

    def test_silent_log_close_failure_blocks_verified_cleanup(self):
        output = self.output("silent-log-close")
        original_open = Path.open
        owned_streams = []
        closed_processes = []
        jobs = [
            ("first", python_command("print('first')")),
            ("second", python_command("print('second')")),
        ]

        class SilentCloseLog:
            def __init__(self, stream):
                self.stream = stream
                owned_streams.append(stream)

            @property
            def closed(self):
                return self.stream.closed

            def close(self):
                # A silent failure: no exception, but the log remains open.
                pass

            def __getattr__(self, name):
                return getattr(self.stream, name)

        def open_log(path, *args, **kwargs):
            stream = original_open(path, *args, **kwargs)
            if path == output / "first.log" and args and args[0] == "xb":
                return SilentCloseLog(stream)
            return stream

        class FakeProcess:
            def __init__(self, command, **kwargs):
                self.command = command

            def poll(self):
                raise RuntimeError("synthetic comparison poll failure")

            def close(self):
                closed_processes.append(self.command)

        try:
            with patch.object(Path, "open", autospec=True, side_effect=open_log):
                with patch.object(coordinator, "OwnedProcess", FakeProcess):
                    with self.assertRaisesRegex(
                            RuntimeError, "synthetic comparison poll failure"):
                        coordinator.run_comparisons(jobs, output, coordinator.source_hashes())
        finally:
            for stream in owned_streams:
                stream.close()

        self.assertEqual(closed_processes, [command for _, command in jobs])
        interruption = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertFalse(interruption["cleanup_verified"])
        self.assertEqual(interruption["error_type"], "RuntimeError")
        self.assertEqual(interruption["message"], "synthetic comparison poll failure")
        self.assertEqual(interruption["cleanup_errors"], [{
            "error_type": "RuntimeError",
            "message": "Comparison log remained open after close",
        }])
        checkpoint = json.loads((output / "status.json").read_bytes())
        self.assertEqual(checkpoint["status"], "failed")
        self.assertFalse(checkpoint["cleanup_verified"])
        self.assertEqual(checkpoint["cleanup_errors"], interruption["cleanup_errors"])
        self.assertFalse((output / "first-run.json").exists())
        self.assertFalse((output / "second-run.json").exists())

    def test_generator_jobs_launch_and_keep_declared_manifest_order(self):
        output = self.output()
        jobs = ((name, python_command(f"print({name!r}, flush=True)"))
                for name in ("one", "two"))
        results = coordinator.run_comparisons(
            jobs, output, coordinator.source_hashes())
        self.assertEqual([item["phase"] for item in results], ["one", "two"])
        for item in results:
            self.assertEqual(item["return_code"], 0)
            self.assertEqual(item["log_sha256"],
                             sha256((self.root / item["log"]).read_bytes()).hexdigest())
        self.assertTrue((output / "one-run.json").is_file())
        self.assertTrue((output / "two-run.json").is_file())

    def test_collected_comparison_artifacts_cannot_change_before_batch_acceptance(self):
        command = python_command("print('completed', flush=True)")
        for filename, error_text in (
                ("one.log", "log changed after collection"),
                ("one-run.json", "run manifest changed after collection")):
            with self.subTest(filename=filename):
                output = self.output("tamper-" + filename.replace(".", "-"))
                artifact = output / filename
                real_file_sha = coordinator.file_sha
                log_reads = 0
                tampered = False

                def replace_before_final_check(path):
                    nonlocal log_reads, tampered
                    if path == output / "one.log":
                        log_reads += 1
                    if path == artifact and not tampered and (
                            filename != "one.log" or log_reads == 2):
                        tampered = True
                        artifact.write_bytes(artifact.read_bytes() + b" ")
                    return real_file_sha(path)

                with patch.object(coordinator, "file_sha",
                                  side_effect=replace_before_final_check):
                    with self.assertRaisesRegex(ValueError, error_text):
                        coordinator.run_comparisons(
                            [("one", command)], output, coordinator.source_hashes())
                self.assertTrue(tampered)
                progress = json.loads((output / "status.json").read_bytes())
                self.assertEqual(progress["status"], "failed")
                self.assertTrue(progress["not_a_successful_measurement"])
                self.assertEqual(progress["completed"], ["one"])
                self.assertTrue(progress["cleanup_verified"])

    def test_empty_comparison_iterator_fails_before_status_or_manifest(self):
        output = self.output()
        with self.assertRaisesRegex(ValueError, "At least one"):
            coordinator.run_comparisons(
                iter(()), output, coordinator.source_hashes())
        self.assertFalse((output / "status.json").exists())
        self.assertFalse((output / "comparison-interruptions.json").exists())

    def test_cleanup_failure_after_zero_exit_is_not_a_valid_measurement(self):
        output = self.output()
        real_owner = coordinator.OwnedProcess

        class FailedFinalCleanup:
            def __init__(self, *args, **kwargs):
                self.owner = real_owner(*args, **kwargs)
                self.closes = 0

            def poll(self):
                return self.owner.poll()

            def close(self):
                self.owner.close()
                self.closes += 1
                if self.closes == 2:
                    raise RuntimeError("synthetic cleanup verification failure")

        with patch.object(coordinator, "OwnedProcess", FailedFinalCleanup):
            with self.assertRaisesRegex(RuntimeError, "cleanup failed"):
                coordinator.run_comparisons(
                    [("clean-exit", python_command("print('done', flush=True)"))],
                    output, coordinator.source_hashes())
        recorded = json.loads((output / "clean-exit-run.json").read_bytes())
        self.assertEqual(recorded["return_code"], 0)
        interrupted = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interrupted["completed"], ["clean-exit"])
        self.assertEqual(interrupted["interrupted_or_uncollected"], [])
        self.assertFalse(interrupted["cleanup_verified"])
        self.assertTrue(interrupted["not_a_successful_measurement"])
        self.assertEqual(interrupted["error_type"], "RuntimeError")
        self.assertEqual(interrupted["message"], "synthetic cleanup verification failure")
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["status"], "failed")
        self.assertFalse(progress["cleanup_verified"])
        self.assertEqual(progress["error_type"], "RuntimeError")

    def test_failed_concurrent_comparison_cancels_other_owned_tree(self):
        output = self.output()
        marker = output / "slow-heartbeat"
        failure_source = """
from pathlib import Path
import sys
import time
marker = Path(sys.argv[1])
deadline = time.monotonic() + 3
while not marker.exists() or not marker.stat().st_size:
    if time.monotonic() >= deadline:
        raise RuntimeError("slow worker did not start")
    time.sleep(0.005)
print("failed-comparison", flush=True)
sys.exit(9)
"""
        failure = python_command(failure_source, marker)
        slow = python_command(LEADER, HEARTBEAT, marker, "wait")
        with self.assertRaisesRegex(RuntimeError, "failed with exit 9"):
            coordinator.run_comparisons(
                [("failed-first", failure), ("slow-second", slow)],
                output, coordinator.source_hashes())
        failure_result = json.loads((output / "failed-first-run.json").read_bytes())
        self.assertEqual(failure_result["return_code"], 9)
        self.assertIn(b"failed-comparison", (output / "failed-first.log").read_bytes())
        self.assertTrue((output / "slow-second.log").is_file())
        interrupted = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertEqual(interrupted["schema"], "ALR-TABLE-ROUND92-COMPARISON-INTERRUPTIONS-1")
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["phase"], "native_comparisons")
        self.assertEqual(progress["status"], "failed")
        self.assertEqual(progress["completed"], ["failed-first"])
        self.assertEqual(progress["interrupted_or_uncollected"], ["slow-second"])
        self.assertTrue(progress["not_a_successful_measurement"])
        self.assertEqual(interrupted["completed"], ["failed-first"])
        self.assertTrue(interrupted["cleanup_verified"])
        self.assertTrue(interrupted["not_a_successful_measurement"])
        self.assertEqual(interrupted["error_type"], "RuntimeError")
        self.assertIn("failed with exit 9", interrupted["message"])
        self.assertEqual(len(interrupted["interrupted_or_uncollected"]), 1)
        partial = interrupted["interrupted_or_uncollected"][0]
        self.assertEqual(partial["phase"], "slow-second")
        self.assertFalse(partial["completed_run"])
        self.assertIsNone(partial["return_code"])
        self.assertEqual(partial["log_sha256"],
                         sha256((output / "slow-second.log").read_bytes()).hexdigest())
        if marker.exists():
            self.assert_heartbeat_stopped(marker)
        # It must not wait for the four-second leader in the unrelated job;
        # cancellation is a prerequisite for ending the collection loop.
        self.assertFalse((output / "slow-second-run.json").exists())

    def test_source_tampering_prevents_child_launch(self):
        frozen = coordinator.source_hashes()
        output = self.output()
        marker = output / "must-not-exist"
        (self.root / "scripts/v9_9_3_a.py").write_bytes(b"# untested replacement\n")
        command = python_command("from pathlib import Path; import sys; Path(sys.argv[1]).touch()", marker)
        with self.assertRaises(ValueError):
            coordinator.run_one(command, output, "blocked", frozen)
        self.assertFalse(marker.exists())
        self.assertFalse((output / "blocked.log").exists())

    def test_source_changed_during_successful_stage_never_reports_completed(self):
        output = self.output()
        source = self.root / "scripts/v9_9_3_a.py"
        frozen = coordinator.source_hashes()
        command = python_command(
            "from pathlib import Path; import sys; "
            "Path(sys.argv[1]).write_bytes(b'changed during stage'); "
            "print('child-exited-zero', flush=True)", source)
        with self.assertRaisesRegex(ValueError, "Research sources changed"):
            coordinator.run_one(command, output, "source-changed", frozen)
        run = json.loads((output / "source-changed-run.json").read_bytes())
        self.assertEqual(run["return_code"], 0)
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["status"], "failed")
        self.assertTrue(progress["not_a_successful_measurement"])
        self.assertEqual(progress["error_type"], "ValueError")
        self.assertEqual(progress["log_sha256"], run["log_sha256"])
        self.assertIn(b"child-exited-zero", (output / "source-changed.log").read_bytes())

    def test_single_stage_artifacts_cannot_change_before_completion(self):
        command = python_command("print('stage-finished', flush=True)")
        for filename, error_text in (
                ("stage.log", "log changed after collection"),
                ("stage-run.json", "run manifest changed after collection")):
            with self.subTest(filename=filename):
                output = self.output("single-" + filename.replace(".", "-"))
                artifact = output / filename
                original_require_sources = coordinator.require_sources
                calls = 0

                def tamper_after_run_is_frozen(sources):
                    nonlocal calls
                    calls += 1
                    original_require_sources(sources)
                    if calls == 2:
                        artifact.write_bytes(artifact.read_bytes() + b" ")

                with patch.object(coordinator, "require_sources",
                                  side_effect=tamper_after_run_is_frozen):
                    with self.assertRaisesRegex(ValueError, error_text):
                        coordinator.run_one(
                            command, output, "stage", coordinator.source_hashes())
                self.assertEqual(calls, 2)
                progress = json.loads((output / "status.json").read_bytes())
                self.assertEqual(progress["status"], "failed")
                self.assertEqual(progress["error_type"], "ValueError")
                self.assertTrue(progress["not_a_successful_measurement"])
                self.assertEqual(progress["return_code"], 0)

    def test_completed_stage_evidence_can_be_reaudited_before_aggregate_publish(self):
        command = python_command("print('frozen-stage', flush=True)")
        for filename, message in (
                ("stage.log", "log changed after collection"),
                ("stage-run.json", "run manifest changed after collection")):
            with self.subTest(filename=filename):
                output = self.output("late-" + filename.replace(".", "-"))
                record = coordinator.run_one(
                    command, output, "stage", coordinator.source_hashes())
                coordinator.verify_stage_artifacts(record, output)
                artifact = output / filename
                artifact.write_bytes(artifact.read_bytes() + b" ")
                with self.assertRaisesRegex(ValueError, message):
                    coordinator.verify_stage_artifacts(record, output)
                # A later audit must never rewrite the frozen evidence.
                self.assertTrue(artifact.read_bytes().endswith(b" "))

    def test_failed_stage_retains_log_and_completed_result_without_overwrite(self):
        frozen = coordinator.source_hashes()
        output = self.output()
        command = python_command("import sys; print('synthetic failure', flush=True); sys.exit(7)")
        with self.assertRaises(RuntimeError):
            coordinator.run_one(command, output, "failed", frozen)
        log = output / "failed.log"
        before = log.read_bytes()
        result = json.loads((output / "failed-run.json").read_bytes())
        self.assertEqual(result["return_code"], 7)
        self.assertEqual(result["log_sha256"], sha256(before).hexdigest())
        self.assertIn(b"synthetic failure", before)
        status_path = output / "status.json"
        status_before = status_path.read_bytes()
        failure_status = json.loads(status_before)
        self.assertEqual(failure_status["status"], "failed")
        self.assertEqual(failure_status["return_code"], 7)
        self.assertTrue(failure_status["not_a_successful_measurement"])
        with self.assertRaises(FileExistsError):
            coordinator.run_one(command, output, "failed", frozen)
        self.assertEqual(log.read_bytes(), before)
        self.assertEqual(status_path.read_bytes(), status_before)

    def test_completed_stage_closes_descendants_before_freezing_log(self):
        output = self.output()
        marker = output / "heartbeat"
        result = coordinator.run_one(python_command(LEADER, HEARTBEAT, marker, "exit"),
                                     output, "finished", coordinator.source_hashes())
        self.assert_heartbeat_stopped(marker)
        log = output / "finished.log"
        self.assertIn(b"descendant-started", log.read_bytes())
        self.assertEqual(result["log_sha256"], sha256(log.read_bytes()).hexdigest())
        progress = json.loads((output / "status.json").read_bytes())
        self.assertEqual(progress["status"], "completed")
        self.assertEqual(progress["return_code"], 0)
        self.assertFalse(progress["not_a_successful_measurement"])

    def test_source_failure_cleans_all_concurrent_children_and_preserves_logs(self):
        output = self.output()
        markers = [output / "heartbeat-one", output / "heartbeat-two"]
        source = self.root / "scripts/v9_9_3_a.py"
        mutate = r"""
from pathlib import Path
import sys
import time
deadline = time.monotonic() + 3
while not all(Path(path).exists() and Path(path).stat().st_size for path in sys.argv[2:]):
    if time.monotonic() >= deadline:
        raise RuntimeError('concurrent children did not start')
    time.sleep(0.005)
Path(sys.argv[1]).write_text('# changed during child execution\n', encoding='ascii')
print('source-change-recorded', flush=True)
"""
        jobs = [("mutating", python_command(mutate, source, *markers))]
        jobs.extend((f"worker-{index}", python_command(LEADER, HEARTBEAT, marker, "wait"))
                    for index, marker in enumerate(markers))
        with self.assertRaises(ValueError):
            coordinator.run_comparisons(jobs, output, coordinator.source_hashes())
        for marker in markers:
            self.assert_heartbeat_stopped(marker)
        for name, _ in jobs:
            self.assertTrue((output / (name + ".log")).is_file())
        self.assertIn(b"source-change-recorded", (output / "mutating.log").read_bytes())
        interrupted = json.loads((output / "comparison-interruptions.json").read_bytes())
        self.assertTrue(interrupted["not_a_successful_measurement"])
        self.assertTrue(interrupted["cleanup_verified"])
        self.assertTrue(interrupted["interrupted_or_uncollected"])


class DiscoveryRecordingRunner(unittest.TextTestRunner):
    """Emit the count from unittest's actual loader, including inherited tests."""

    def run(self, test):
        # Keep the machine-readable discovery marker on stdout. unittest's
        # progress/summary uses stderr, which Windows PowerShell 5.1 may wrap
        # when redirecting native stderr records.
        print(f"ALR_EXPECTED_TESTS={test.countTestCases()}", file=sys.stdout, flush=True)
        return super().run(test)


class DiscoveryRecordingRunnerTests(unittest.TestCase):
    def test_runner_reports_unittest_count_including_inherited_cases(self):
        class SharedCases(unittest.TestCase):
            def test_inherited_case(self):
                self.assertTrue(True)

        class ConcreteCases(SharedCases):
            def test_concrete_case(self):
                self.assertTrue(True)

        suite = unittest.defaultTestLoader.loadTestsFromTestCase(ConcreteCases)
        expected_count = suite.countTestCases()
        discovery_output = StringIO()
        test_output = StringIO()
        original_stdout = sys.stdout
        try:
            sys.stdout = discovery_output
            result = DiscoveryRecordingRunner(stream=test_output, verbosity=0).run(suite)
        finally:
            sys.stdout = original_stdout

        self.assertTrue(result.wasSuccessful())
        self.assertEqual(expected_count, 2)
        self.assertEqual(discovery_output.getvalue().splitlines(), ["ALR_EXPECTED_TESTS=2"])
        self.assertIn("Ran 2 tests", test_output.getvalue())
        self.assertIn("OK", test_output.getvalue())


if __name__ == "__main__":
    unittest.main(verbosity=2, testRunner=DiscoveryRecordingRunner)
