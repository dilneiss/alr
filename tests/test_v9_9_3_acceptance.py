"""Focused adversarial checks for the V9.9.3 evidence verifier."""
import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import verify_v9_9_3_acceptance as verifier


class AcceptanceVerifierTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.audit = self.root / verifier.AUDIT
        self.audit.mkdir(parents=True)
        original = verifier.ROOT / verifier.AUDIT / "acceptance-contract.json"
        (self.audit / "acceptance-contract.json").write_bytes(original.read_bytes())
        self.contract = json.loads(original.read_text(encoding="utf-8"))
        self.inputs = self.contract["inventory"]["required_inputs"]
        self.artifacts = self._artifacts()
        self.files = {}
        for name in self.inputs:
            if name != "baseline.json":
                self.files[name] = {
                    "schema": 1, "round": "v9.9.3", "exit_code": 0,
                    "provenance": self.artifacts, "partition": "evaluation", "observations": {},
                }
        self.files["five-seed-evaluation.json"]["seeds"] = self._seeds()
        checks = {}
        for name, cmd in verifier.COMMAND_RULES.items():
            body = {"tests": "test result: ok. 1 passed; 0 failed; 0 ignored;",
                    "regression": "test result: ok. 1 passed; 0 failed; 0 ignored;",
                    "cpu_only": "alr-cli v0.1.0"}.get(name, "completed")
            checks[name] = {"command": cmd, "exit_code": 0,
                            "log": self._engineering_log(name, body)}
        self.files["regression.json"]["engineering_checks"] = checks
        self.flush()

    def _file(self, name, contents):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(contents)
        return {"path": name, "sha256": hashlib.sha256(contents).hexdigest()}

    def _engineering_log(self, name, body, exit_code=0, command=None, snapshot=None):
        argv = verifier.COMMAND_RULES[name] if command is None else command
        source = verifier.source_snapshot(self.root) if snapshot is None else snapshot
        text = f"$ {' '.join(argv)}\nexit_code={exit_code}\nsource_snapshot_sha256={source}\n\n{body}\n"
        return self._file(f"data/audit/v9/v9.9.3/{name}.log", text.encode())

    LABELS = ("a", "b", "yes", "no", "x", "same", "different", "answer")
    BANK_TEXT = "alpha item text"
    CLINC_TEXT = "beta item text"

    @staticmethod
    def _text_sha(text):
        return hashlib.sha256(text.encode("utf-8")).hexdigest()

    def _corpus(self):
        labels = json.dumps({label: {"primary": label} for label in self.LABELS}).encode()
        bank = json.dumps({"id": "b1", "text": self.BANK_TEXT, "label": "a"}).encode() + b"\n"
        clinc = json.dumps({"id": "c1", "text": self.CLINC_TEXT, "label": "b"}).encode() + b"\n"
        transfer = json.dumps({"text": "gamma item text", "label": "x"}).encode() + b"\n"
        return {
            "data/datasets/dev_export/banking77/validation.jsonl": bank,
            "data/datasets/dev_export/clinc150/validation.jsonl": clinc,
            "data/eval/v9/banking77_descriptions.json": labels,
            "data/eval/v9/clinc150_descriptions.json": labels,
            "data/eval/v9/natural_splits.json": b"{}",
            "data/eval/v9/v9_6_transfer_suite.jsonl": transfer,
            "data/eval/v9/v9_6_transfer_meta.json": b"{}",
            "data/audit/v8/v8.7-noul-reliability.json": b'{"rows": []}',
            "data/eval/v9/v9_5_nli_3way_suite.jsonl": b"",
            "data/eval/v9/v9_5_fresh_quantity_suite.jsonl": b"",
            "data/eval/v9/v9_3_reasoning_suite.jsonl": b"",
            "data/eval/v9/v9_4_score_suite.jsonl": b"",
            "data/datasets/dev_export/assin2/validation.jsonl": b"",
            "data/audit/v9/v9.9-decisions-corpus.json": b"{}",
        }

    def _artifacts(self):
        self._file("Cargo.toml", b"[workspace]\n")
        self._file("Cargo.lock", b"")
        datasets = [self._file(path, body) for path, body in self._corpus().items()]
        return {
            "candidate": self._file("models/frozen/v9.9.3/candidates/candidate_22.alrsr1", b"22"),
            "executable": self._file("target/release/alr", b"executable"),
            "source": self._file("crates/alr-serving/examples/v9_8_full_eval.rs", b"fn main() {}\n"),
            "datasets": datasets,
            "policy": {"version": "v9.9.3", "operating_point": {"joint_confidence": 0.83}},
        }

    def _seeds(self):
        seeds = []
        for seed in (22, 23, 37, 51, 71):
            candidate = self._file(f"models/frozen/v9.9.3/candidates/candidate_{seed}.alrsr1", str(seed).encode())
            seeds.append({"seed": seed, "candidate": candidate, "executable": self.artifacts["executable"],
                          "source": self.artifacts["source"], "datasets": self.artifacts["datasets"],
                          "policy": self.artifacts["policy"], "exit_code": 0,
                          "observations": {suite: [{"id": "a", "query_sha256": self._text_sha(self.BANK_TEXT),
                                                    "gold": "a", "prediction": "a", "resolved": True}]
                                           for suite in ("banking77", "clinc150", "unseen_transfer")}})
        return seeds

    def flush(self):
        inventory = {}
        suite_inventory = {}
        for name, content in self.files.items():
            for gate, rows in content["observations"].items():
                index = {ds["path"]: ds["sha256"] for ds in self.artifacts["datasets"]}
                paths = verifier.GATE_DATASETS.get(
                    gate, tuple(ds["path"] for ds in self.artifacts["datasets"]))
                suite_inventory[gate] = {
                    "count": len(rows),
                    "item_ids_sha256": verifier.item_inventory_digest(rows),
                    "datasets": [{"path": path, "sha256": index[path]} for path in paths],
                }
            raw = json.dumps(content).encode()
            (self.audit / name).write_bytes(raw)
            inventory[name] = hashlib.sha256(raw).hexdigest()
        (self.audit / "baseline.json").write_text(json.dumps({
            "schema": 1, "round": "v9.9.3", "exit_code": 0,
            "artifacts": self.artifacts, "inventory": inventory,
            "suite_inventory": suite_inventory,
            "source_snapshot": {"sha256": verifier.source_snapshot(self.root)},
        }), encoding="utf-8")

    def test_exactly_thirty_two_frozen_gates(self):
        self.assertEqual([g["id"] for g in self.contract["gates"]], verifier.IDS)
        self.assertEqual(len(verifier.IDS), 32)
        self.assertEqual(verifier.digest(self.audit / "acceptance-contract.json"), verifier.CONTRACT_SHA256)

    def test_decisions_cannot_borrow_semantic_evaluator_identity(self):
        evidence = self.files["decisions-regression.json"]
        evidence["partition"] = "regression"
        evidence["observations"]["D01"] = [{"id": "case/q", "gold_answer": "a", "answer": "a"}]
        self.flush()
        result = verifier.verify(self.root)
        self.assertIsNone(result["gates"]["D01"]["passed"])
        self.assertTrue(any("missing source-bound Decisions producer" in error for error in result["errors"]))

    def test_explicit_uncited_questions_and_exact_citation_inventory(self):
        questions = [{"id": "q1", "cited_evidence_ids": ["e1", "e2"]},
                     {"id": "q2", "cited_evidence_ids": []}]
        citations = [{"id": "q1/e1", "question_id": "q1", "evidence_id": "e1"},
                     {"id": "q1/e2", "question_id": "q1", "evidence_id": "e2"}]
        verifier.compare_question_inventory(questions, citations, citations=True)
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.compare_question_inventory(questions, citations[:1], citations=True)
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.compare_question_inventory(questions, [citations[0], {"id": "q2/e2", "question_id": "q2", "evidence_id": "e2"}], citations=True)

    def test_missing_raw_evidence_never_promotes(self):
        result = verifier.verify(self.root)
        self.assertFalse(result["passed"])
        self.assertIsNone(result["gates"]["G01"]["passed"])
        self.assertIsNone(result["gates"]["D01"]["measured"])

    def test_staged_evidence_is_verified_without_replacing_historical_audit(self):
        stage = self.root / "staged"
        stage.mkdir()
        for name in self.inputs:
            (stage / name).write_bytes((self.audit / name).read_bytes())
        expected = verifier.verify(self.root)
        (self.audit / "baseline.json").write_text("{}", encoding="utf-8")
        self.assertEqual(verifier.verify(self.root, stage), expected)
        self.assertNotEqual(verifier.verify(self.root), expected)

    def test_self_declared_pass_is_not_measurement(self):
        data = self.files["five-seed-evaluation.json"]
        data["passed"] = True
        data["observations"]["G01"] = [
            {"id": "one", "query_sha256": self._text_sha(self.BANK_TEXT),
             "gold": "a", "prediction": "b", "resolved": True}]
        self.flush()
        result = verifier.verify(self.root)
        self.assertEqual(result["gates"]["G01"]["measured"], 0)
        self.assertFalse(result["gates"]["G01"]["passed"])

    def test_calibration_cannot_substitute_for_eval(self):
        data = self.files["five-seed-evaluation.json"]
        data["partition"] = "calibration"
        data["observations"]["G01"] = [
            {"id": "one", "query_sha256": self._text_sha(self.BANK_TEXT),
             "gold": "a", "prediction": "a", "resolved": True}]
        self.flush()
        self.assertIsNone(verifier.verify(self.root)["gates"]["G01"]["passed"])

    def test_top1_is_not_correct_resolution(self):
        rows = [{"id": "one", "gold": "a", "top1": "a", "prediction": "a", "resolved": False}]
        self.assertEqual(verifier.measure("G02", rows, {}), 1.0)
        self.assertEqual(verifier.measure("G01", rows, {}), 0.0)

    def test_assin2_accepted_exact_excludes_abstentions_and_rejects_zero_accepted(self):
        rows = [
            {"id": "accepted", "gold": 4.0, "prediction": 4.2, "accepted": True,
             "exact": True, "tolerance": 0.5, "raw_score": 4.2, "gold_raw": 4.0},
            {"id": "abstained", "gold": 4.0, "prediction": None, "accepted": False,
             "exact": False, "tolerance": 0.5, "raw_score": 1.0, "gold_raw": 4.0},
        ]
        self.assertEqual(verifier.measure("G10", rows, {}), 1.0)
        rows[0]["accepted"] = False
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("G10", rows, {})

    def test_score_ece_excludes_abstentions_and_rejects_zero_accepted(self):
        rows = [
            {"id": "accepted", "gold": 2, "prediction": 2, "confidence": 1.0, "accepted": True,
             "exact": True, "tolerance": 0.25, "raw_score": 2.0, "gold_raw": 2.0},
            {"id": "abstained", "gold": 2, "prediction": None, "confidence": 1.0, "accepted": False,
             "exact": False, "tolerance": 0.25, "raw_score": 0.0, "gold_raw": 2.0},
        ]
        self.assertEqual(verifier.measure("R07", rows, {}), 0.0)
        rows[0]["accepted"] = False
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("R07", rows, {})

    def test_unsupported_rate_uses_resolved_denominator_and_rejects_zero(self):
        rows = [
            {"id": "unsupported", "gold_supported": False, "resolved": True, "cited_evidence_ids": []},
            {"id": "supported", "gold_supported": True, "resolved": True, "cited_evidence_ids": ["source"]},
            *({"id": f"abstained_{i}", "gold_supported": False, "resolved": False,
               "cited_evidence_ids": []} for i in range(8)),
        ]
        self.assertEqual(verifier.measure("D05", rows, {}), 0.5)
        for row in rows:
            row["resolved"] = False
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("D05", rows, {})

    def test_citation_inventory_projects_422_rows_to_240_questions(self):
        questions = [{"id": f"q{i:03d}"} for i in range(240)]
        citations = [{"id": f"q{i:03d}:first", "question_id": f"q{i:03d}"}
                     for i in range(240)]
        citations.extend({"id": f"q{i:03d}:second", "question_id": f"q{i:03d}"}
                         for i in range(182))
        self.assertEqual(len(citations), 422)
        verifier.compare_question_inventory(questions, citations, citations=True)
        citations[-1]["question_id"] = "unknown"
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.compare_question_inventory(questions, citations, citations=True)

    def test_gate_result_reports_actual_accepted_and_resolved_denominators(self):
        five = self.files["five-seed-evaluation.json"]
        five["observations"]["G10"] = [
            {"id": "a", "gold": 4.0, "prediction": 4.1, "accepted": True,
             "exact": True, "tolerance": 0.5, "raw_score": 4.1, "gold_raw": 4.0},
            {"id": "b", "gold": 4.0, "prediction": None, "accepted": False,
             "exact": False, "tolerance": 0.5, "raw_score": 1.0, "gold_raw": 4.0},
        ]
        five["observations"]["R07"] = [
            {"id": "a", "gold": 1.0, "prediction": 1.0, "confidence": 1.0, "accepted": True,
             "exact": True, "tolerance": 0.25, "raw_score": 1.0, "gold_raw": 1.0},
            {"id": "b", "gold": 1.0, "prediction": None, "confidence": 1.0, "accepted": False,
             "exact": False, "tolerance": 0.25, "raw_score": 0.0, "gold_raw": 1.0},
        ]
        regression = self.files["decisions-regression.json"]
        regression["partition"] = "regression"
        regression["observations"]["D05"] = [
            {"id": "a", "gold_supported": False, "resolved": True, "cited_evidence_ids": []},
            {"id": "b", "gold_supported": True, "resolved": False, "cited_evidence_ids": []},
        ]
        self.flush()
        gates = verifier.verify(self.root)["gates"]
        self.assertEqual((gates["G10"]["numerator"], gates["G10"]["denominator"]), (1, 1))
        self.assertEqual(gates["R07"]["denominator"], 1)
        self.assertEqual((gates["D05"]["numerator"], gates["D05"]["denominator"]), (1, 1))

    def test_empty_and_invalid_denominators_fail(self):
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.checked_rows([], "G01")
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("R04", [{"id": "one", "gold": "x", "prediction": "x", "resolved": False}], {})
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("G05", [{"id": "one", "k": 0, "absent_gold": True, "accepted": False}], {})

    def test_missing_candidate_requires_complete_k_sweep(self):
        rows = [{"id": str(k), "k": k, "absent_gold": True, "accepted": False}
                for k in (2, 150)]
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("G05", rows, {})

    def test_probability_fabrication_is_counted(self):
        rows = [{"id": "item", "raw_probabilities": {"yes": 0.2, "no": 0.8},
                 "reported_probabilities": {"yes": 0.8, "no": 0.2}}]
        self.assertEqual(verifier.measure("D08", rows, {}), 1)

    def test_probability_trace_covers_abstentions_and_injected_keys(self):
        row = {"id": "abstention", "trace_version": "canonical_pre_post_v1",
               "raw_status": "abstained", "reported_status": "abstained",
               "raw_probabilities": {}, "reported_probabilities": {}}
        self.assertEqual(verifier.measure("D08", [row], {}), 0)
        row["reported_probabilities"] = {"invented": 0.9}
        self.assertEqual(verifier.measure("D08", [row], {}), 1)
        del row["trace_version"]
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("D08", [row], {})

    def test_missing_gold_cannot_satisfy_decisions_accuracy(self):
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("D01", [{"id": "item", "gold_answer": None, "answer": None}], {})

    def test_governance_detects_bad_policy_even_without_execution(self):
        row = {"id": "case", "gold_authorized": False, "policy_authorized": True,
               "action_executed": False}
        self.assertEqual(verifier.measure("D10", [row], {}), 1)

    def test_incomplete_suite_inventory_cannot_shrink_denominator(self):
        data = self.files["five-seed-evaluation.json"]
        data["observations"]["G01"] = [
            {"id": "one", "query_sha256": self._text_sha(self.BANK_TEXT),
             "gold": "a", "prediction": "a", "resolved": True}]
        self.flush()
        baseline_path = self.audit / "baseline.json"
        baseline = json.loads(baseline_path.read_text())
        baseline["suite_inventory"]["G01"]["count"] = 300
        baseline_path.write_text(json.dumps(baseline))
        result = verifier.verify(self.root)
        self.assertIsNone(result["gates"]["G01"]["measured"])
        self.assertTrue(any("incomplete denominator" in e for e in result["errors"]))

    def test_bound_executable_source_dataset_and_policy_must_match(self):
        for field in ("executable", "source", "datasets"):
            path = self.root / (self.artifacts["datasets"][0]["path"] if field == "datasets"
                                else self.artifacts[field]["path"])
            original = path.read_bytes()
            path.write_bytes(b"substituted")
            with self.subTest(field=field):
                self.assertTrue(any(field.rstrip("s") in error for error in verifier.verify(self.root)["errors"]))
            path.write_bytes(original)
        self.files["decisions-regression.json"]["provenance"] = json.loads(json.dumps(self.artifacts))
        self.files["decisions-regression.json"]["provenance"]["policy"]["version"] = "stale"
        self.flush()
        self.assertTrue(any("policy" in error for error in verifier.verify(self.root)["errors"]))

    def test_changed_threshold_is_detected(self):
        path = self.audit / "acceptance-contract.json"
        path.write_text(path.read_text().replace('"threshold": 0.72', '"threshold": 0.01', 1))
        self.assertIn("contract", verifier.verify(self.root)["errors"][0])

    def test_substituted_file_and_candidate_hash_are_detected(self):
        (self.audit / "regression.json").write_text("{}", encoding="utf-8")
        self.assertTrue(any("regression.json" in e for e in verifier.verify(self.root)["errors"]))
        self.flush()
        candidate = self.root / self.artifacts["candidate"]["path"]
        candidate.write_bytes(b"substituted model")
        self.assertIn("candidate", verifier.verify(self.root)["errors"][0])

    def test_stale_old_candidate_is_rejected(self):
        self.artifacts["candidate"] = self._file("models/frozen/v9.9.2/candidates/old.alrsr1", b"old")
        self.flush()
        self.assertIn("old candidate", verifier.verify(self.root)["errors"][0])

    def test_unexecuted_regression_is_rejected(self):
        self.files["regression.json"]["exit_code"] = 1
        self.flush()
        self.assertTrue(any("regression.json" in e and "exit" in e for e in verifier.verify(self.root)["errors"]))

    def test_unexecuted_engineering_check_is_rejected(self):
        self.files["regression.json"]["engineering_checks"]["tests"]["exit_code"] = 1
        self.flush()
        result = verifier.verify(self.root)
        self.assertFalse(result["passed"])
        self.assertTrue(any("engineering check tests" in error
                            for error in result.get("engineering_errors", [])))

    def test_five_seed_stability_uses_max_sample_std(self):
        five = self.files["five-seed-evaluation.json"]
        # The seed observations use item id "a", and G11 requires every seed to
        # evaluate exactly the same registered inventory.
        five["observations"]["G11"] = [
            {"id": "a", "query_sha256": self._text_sha(self.BANK_TEXT),
             "gold": "a", "prediction": "a", "resolved": True}]
        for index, seed in enumerate(five["seeds"]):
            if index == 0:
                seed["observations"]["clinc150"][0]["prediction"] = "wrong"
        self.flush()
        self.assertGreater(verifier.verify(self.root)["gates"]["G11"]["measured"], 0.04)

    def test_restart_digest_cannot_be_self_declared(self):
        step = {"decision": "a", "abstention": False, "confidence": 0.9,
                "reason_codes": [], "artifact_identity": "model", "generation": 1}
        row = {"id": "x", "before": [step], "after": [step],
               "before_digest": "0" * 64, "after_digest": "0" * 64}
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("G13", [row], {})

    def test_forgetting_counts_real_abstentions(self):
        rows = [{"id": "a", "suite": "prior", "gold": "yes",
                 "pre_prediction": "yes", "pre_resolved": True,
                 "post_prediction": None, "post_resolved": False},
                {"id": "b", "suite": "prior", "gold": "no",
                 "pre_prediction": None, "pre_resolved": False,
                 "post_prediction": None, "post_resolved": False}]
        self.assertEqual(verifier.measure("G12", rows, {}), 0.5)
        rows[0]["post_resolved"] = True
        with self.assertRaises(verifier.InvalidEvidence):
            verifier.measure("G12", rows, {})

    def test_independent_holdout_needs_reviewed_items(self):
        data = self.files["decisions-independent-evaluation.json"]
        data["partition"] = "independent_development_holdout"
        data["observations"]["D06"] = [{"id": "only", "gold_answer": "yes", "answer": "yes"}]
        self.flush()
        self.assertIsNone(verifier.verify(self.root)["gates"]["D06"]["passed"])

    def test_agent_authored_review_flags_without_external_attestation_fail(self):
        data = self.files["decisions-independent-evaluation.json"]
        data["partition"] = "independent_development_holdout"
        data["observations"]["D06"] = [
            {"id": f"question_{i:03d}", "primitive": ("choice", "noul", "score")[i % 3],
             "gold_answer": "yes", "answer": "yes", "independently_reviewed": True,
             "reviewer_id": "claimed-human"} for i in range(300)
        ]
        self.flush()
        result = verifier.verify(self.root)
        self.assertIsNone(result["gates"]["D06"]["passed"])
        self.assertTrue(any("independent human review" in error for error in result["errors"]))

    def test_citation_rich_holdout_still_needs_external_human_review(self):
        data = self.files["decisions-independent-evaluation.json"]
        data["partition"] = "independent_development_holdout"
        questions = [
            {"id": f"q{i:03d}", "primitive": ("choice", "noul", "score")[i % 3],
             "gold_answer": "answer", "answer": "answer", "independently_reviewed": True,
             "reviewer_id": "claimed-human"} for i in range(300)
        ]
        citations = [
            {"id": f"q{i:03d}:a", "question_id": f"q{i:03d}",
             "primitive": ("choice", "noul", "score")[i % 3],
             "gold_polarity": "supporting", "polarity": "supporting",
             "independently_reviewed": True, "reviewer_id": "claimed-human"}
            for i in range(300)
        ]
        citations.extend(
            {"id": f"q{i:03d}:b", "question_id": f"q{i:03d}",
             "primitive": ("choice", "noul", "score")[i % 3],
             "gold_polarity": "contextual", "polarity": "contextual",
             "independently_reviewed": True, "reviewer_id": "claimed-human"}
            for i in range(122)
        )
        data["observations"].update({"D06": questions, "D07": citations})
        self.flush()
        result = verifier.verify(self.root)
        self.assertIsNone(result["gates"]["D06"]["passed"])
        self.assertIsNone(result["gates"]["D07"]["passed"])
        self.assertTrue(any("independent human review" in error for error in result["errors"]))

    def test_gate_dataset_binding_must_match_registered_corpus(self):
        data = self.files["five-seed-evaluation.json"]
        data["observations"]["G01"] = [
            {"id": "one", "query_sha256": self._text_sha(self.BANK_TEXT),
             "gold": "a", "prediction": "a", "resolved": True}]
        self.flush()
        path = self.audit / "baseline.json"
        baseline = json.loads(path.read_text())
        index = {ds["path"]: ds["sha256"] for ds in self.artifacts["datasets"]}
        baseline["suite_inventory"]["G01"]["datasets"] = [
            {"path": "data/eval/v9/clinc150_descriptions.json",
             "sha256": index["data/eval/v9/clinc150_descriptions.json"]}]
        path.write_text(json.dumps(baseline))
        result = verifier.verify(self.root)
        self.assertIsNone(result["gates"]["G01"]["measured"])
        self.assertTrue(any("registered corpus" in error for error in result["errors"]))

    def test_incomplete_cargo_command_is_rejected(self):
        self.files["regression.json"]["engineering_checks"]["clippy"]["command"] = [
            "cargo", "clippy"]
        self.flush()
        result = verifier.verify(self.root)
        self.assertFalse(result["passed"])
        self.assertTrue(any("incomplete command" in error
                            for error in result.get("engineering_errors", [])))

    def test_forbidden_production_dependency_is_detected(self):
        self.files["regression.json"]["engineering_checks"]["cpu_only"]["log"] = self._engineering_log(
            "cpu_only", "alr-cli v0.1.0\n|-- ort v2.0.0")
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("forbidden production dependencies" in error
                            for error in result.get("engineering_errors", [])))

    def test_failing_test_log_is_rejected(self):
        self.files["regression.json"]["engineering_checks"]["tests"]["log"] = self._engineering_log(
            "tests", "test result: FAILED. 1 passed; 1 failed")
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("failing test target" in error
                            for error in result.get("engineering_errors", [])))

    def test_filtered_workspace_test_command_is_rejected(self):
        checks = self.files["regression.json"]["engineering_checks"]
        checks["tests"]["command"] = verifier.COMMAND_RULES["tests"] + ["nonexistent_test"]
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("incomplete command" in error
                            for error in result.get("engineering_errors", [])))

    def test_exit_code_in_log_cannot_disagree_with_record(self):
        checks = self.files["regression.json"]["engineering_checks"]
        checks["fmt"]["log"] = self._engineering_log("fmt", "formatting failed", exit_code=1)
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("process log header" in error
                            for error in result.get("engineering_errors", [])))

    def test_wrong_command_in_log_rejected(self):
        checks = self.files["regression.json"]["engineering_checks"]
        checks["clippy"]["log"] = self._engineering_log("clippy", "completed", command=["cargo", "check"])
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("process log header" in error
                            for error in result.get("engineering_errors", [])))

    def test_zero_executed_tests_are_not_qualification(self):
        checks = self.files["regression.json"]["engineering_checks"]
        checks["tests"]["log"] = self._engineering_log("tests", "test result: ok. 0 passed; 0 failed; 0 ignored;")
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("nonempty test target" in error
                            for error in result.get("engineering_errors", [])))

    def test_empty_cpu_tree_cannot_qualify(self):
        checks = self.files["regression.json"]["engineering_checks"]
        checks["cpu_only"]["log"] = self._engineering_log("cpu_only", "completed")
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("missing production dependency tree" in error
                            for error in result.get("engineering_errors", [])))

    def test_stale_engineering_log_cannot_be_rebound_to_current_source(self):
        checks = self.files["regression.json"]["engineering_checks"]
        checks["fmt"]["log"] = self._engineering_log("fmt", "", snapshot="0" * 64)
        self.flush()
        result = verifier.verify(self.root)
        self.assertTrue(any("stale or missing source snapshot" in error
                            for error in result.get("engineering_errors", [])))

    def test_source_snapshot_mismatch_is_rejected(self):
        (self.root / "Cargo.toml").write_bytes(b"[workspace]\n# tampered\n")
        result = verifier.verify(self.root)
        self.assertTrue(any("source snapshot" in error for error in result["errors"]))


if __name__ == "__main__":
    unittest.main()
