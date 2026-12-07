"""Regression tests for the source-bound engineering recorder."""
import json
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_engineering_evidence as recorder


class EngineeringRecorderTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        (self.root / "Cargo.toml").write_text("[workspace]\n", encoding="utf8")
        (self.root / "Cargo.lock").write_text("", encoding="utf8")
        self.audit = self.root / "audit"
        self.audit.mkdir()
        self.logs = self.audit / "logs"
        self.logs.mkdir()
        self.addCleanup(patch.stopall)
        patch.object(recorder, "ROOT", self.root).start()
        patch.object(recorder, "AUDIT", self.audit).start()
        patch.object(recorder, "LOGS", self.logs).start()
        self.snapshot = recorder.source_snapshot(self.root)

    def test_records_real_failure_without_overwriting(self):
        result = SimpleNamespace(returncode=7, stdout="out", stderr="error")
        with patch.object(recorder.subprocess, "run", return_value=result):
            record = recorder.run("fmt", recorder.COMMANDS["fmt"], self.logs, self.snapshot)
            self.assertEqual(record["exit_code"], 7)
            log = self.root / record["log"]["path"]
            self.assertIn("exit_code=7", log.read_text(encoding="utf8"))
            self.assertIn("source_snapshot_sha256=" + self.snapshot, log.read_text(encoding="utf8"))
            with self.assertRaises(FileExistsError):
                recorder.run("fmt", recorder.COMMANDS["fmt"], self.logs, self.snapshot)

    def test_stale_baseline_refused_without_execution_or_repin(self):
        regression = self.audit / "regression.json"
        baseline = self.audit / "baseline.json"
        regression.write_text(json.dumps({"provenance": {}}), encoding="utf8")
        baseline.write_text(json.dumps({"artifacts": {}, "source_snapshot": {"sha256": "0"*64},
                                        "inventory": {"regression.json": recorder.sha256_file(regression)}}),
                            encoding="utf8")
        before = (baseline.read_bytes(), regression.read_bytes())
        with patch.object(recorder.subprocess, "run") as command:
            self.assertEqual(recorder.main(), 1)
            command.assert_not_called()
        self.assertEqual(before, (baseline.read_bytes(), regression.read_bytes()))

    def test_source_drift_preserves_log_without_returning_record(self):
        def change(*args, **kwargs):
            (self.root / "Cargo.toml").write_text("[workspace]\n# changed", encoding="utf8")
            return SimpleNamespace(returncode=0, stdout="", stderr="")
        with patch.object(recorder.subprocess, "run", side_effect=change):
            with self.assertRaisesRegex(RuntimeError, "changed during"):
                recorder.run("fmt", recorder.COMMANDS["fmt"], self.logs, self.snapshot)
        self.assertTrue((self.logs / "engineering-fmt.log").is_file())

    def test_staged_engineering_recording_leaves_prior_envelope_unchanged(self):
        stage = self.root / "staged"
        stage.mkdir()
        historical = self.audit / "baseline.json"
        historical.write_text("historical", encoding="utf-8")
        regression = stage / "regression.json"
        regression.write_text(json.dumps({"provenance": {}}), encoding="utf-8")
        baseline = stage / "baseline.json"
        baseline.write_text(json.dumps({"artifacts": {}, "source_snapshot": {"sha256": self.snapshot},
                                        "inventory": {"regression.json": recorder.sha256_file(regression)}}),
                            encoding="utf-8")
        with patch.object(recorder.subprocess, "run", return_value=SimpleNamespace(returncode=0, stdout="ok", stderr="")):
            self.assertEqual(recorder.main(stage), 0)
        self.assertEqual(historical.read_text(encoding="utf-8"), "historical")
        records = json.loads(regression.read_text(encoding="utf-8"))["engineering_checks"]
        self.assertEqual(set(records), set(recorder.COMMANDS))
        self.assertTrue(all(row["log"]["path"].startswith("staged/logs/") for row in records.values()))


if __name__ == "__main__":
    unittest.main()
