"""Adversarial provenance and log binding tests for C95."""
import copy
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_build_evidence as builder


class SeedCaptureTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.binary = self.root / "eval.exe"
        self.model = self.root / "model.alrsr1"
        self.log = self.root / "seed104-process.log"
        self.inputs = {p: "d" * 64 for p in builder.SEED_INPUTS}
        self.args = ("a" * 64, "b" * 64, "c" * 64, self.inputs)
        self.raw = {
            "kind": "v9_9_3_per_model_eval", "schema": 1,
            "provenance": {"model_sha256": self.args[0], "executable_sha256": self.args[1],
                           "source_snapshot": self.args[2], "cpu_only_runtime": True,
                           "probe_only": False, "cache_enabled": False, "workers": 8,
                           "dataset_sha256": {p: self.inputs[p] for p in builder.SEED_INPUTS
                                              - builder.CAPTURE_ONLY_INPUTS}},
            "individual_outcomes": {"banking77": []},
        }
        payload_sha = builder.payload_digest(self.raw)
        argv = [str(self.binary.resolve()), "--eval-model", str(self.model.resolve()),
                "--eval-model-json", "--eval-model-json-cases", "--no-cache", "--workers", "8"]
        header = {"argv": argv, "exit_code": 0, "source_snapshot_sha256": self.args[2]}
        self.log.write_text(json.dumps(header) + "\nEVAL_MODEL_JSON " + json.dumps(self.raw)
                            + "\n--- stderr ---\n", encoding="utf-8")
        self.raw["capture"] = {
            "exit_code": 0, "candidate_sha256": self.args[0], "executable_sha256": self.args[1],
            "source_snapshot_sha256": self.args[2], "dataset_sha256": dict(self.inputs),
            "raw_payload_sha256": payload_sha, "argv": argv, "log_sha256": builder.sha(self.log),
        }

    def test_valid_capture_and_process_log(self):
        builder.validate_seed_capture(self.raw, *self.args)
        builder.validate_capture_log(self.raw, self.log, self.binary, self.model)

    def test_stale_and_cached_raw_records_rejected(self):
        for k, v in (("source_snapshot", None), ("model_sha256", "wrong"),
                     ("executable_sha256", "wrong"), ("cache_enabled", True),
                     ("probe_only", True), ("cpu_only_runtime", False)):
            raw = copy.deepcopy(self.raw)
            raw["provenance"][k] = v
            with self.subTest(field=k), self.assertRaises(ValueError):
                builder.validate_seed_capture(raw, *self.args)

    def test_missing_or_changed_input_rejected(self):
        raw = copy.deepcopy(self.raw)
        del raw["capture"]["dataset_sha256"][builder.B77_VALID]
        with self.assertRaisesRegex(ValueError, "process capture"):
            builder.validate_seed_capture(raw, *self.args)
        raw = copy.deepcopy(self.raw)
        raw["provenance"]["dataset_sha256"][builder.B77_DESC] = "wrong"
        with self.assertRaisesRegex(ValueError, "dataset inventory"):
            builder.validate_seed_capture(raw, *self.args)

    def test_mutated_payload_rejected_even_with_current_identity(self):
        raw = copy.deepcopy(self.raw)
        raw["individual_outcomes"]["banking77"] = [{"gold": "changed"}]
        with self.assertRaisesRegex(ValueError, "payload digest"):
            builder.validate_seed_capture(raw, *self.args)

    def test_mutated_log_rejected_even_if_hash_recomputed(self):
        content = self.log.read_text(encoding="utf-8")
        self.log.write_text(content.replace('"exit_code": 0', '"exit_code": 1', 1), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "log digest"):
            builder.validate_capture_log(self.raw, self.log, self.binary, self.model)
        self.raw["capture"]["log_sha256"] = builder.sha(self.log)
        with self.assertRaisesRegex(ValueError, "command or exit"):
            builder.validate_capture_log(self.raw, self.log, self.binary, self.model)

    def test_prior_measurements_not_rebound(self):
        identity = {"candidate": "old", "executable": "old"}
        old = {"provenance": identity, "exit_code": 0, "observations": {"G12": [1]}}
        self.assertEqual(builder.preserve_same_identity(old, identity, "old", "new"), {})
        self.assertEqual(builder.preserve_same_identity(old, {"candidate": "new"}, "s", "s"), {})
        self.assertEqual(builder.preserve_same_identity(old, identity, "s", "s")["observations"],
                         {"G12": [1]})
        old["exit_code"] = 1
        self.assertEqual(builder.preserve_same_identity(old, identity, "s", "s"), {})


if __name__ == "__main__":
    unittest.main()
