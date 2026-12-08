import copy
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from verify_logical_certificate import verify
from verify_binary_language import parse, verify_translation
from verify_certificate_sources import load_json_bytes, load_source_request
from verify_certificate_time import parse_instant, verify_temporal_scope


class PortableCertificateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = Path(__file__).resolve().parents[1] / "docs/decisions/logical-certificate-fixtures.json"
        cls.fixtures = json.loads(path.read_text(encoding="utf-8"))

    @staticmethod
    def original_request(index):
        # Independently specified original inputs, not reconstructed from
        # the response under verification. Match the Rust fixture inventory.
        english = ["The card 101 is active or valid.", "The card 101 is invalid."]
        portuguese = ["O cartão 101 está ativo ou válido.", "O cartão 101 está inválido."]
        records, claim = [
            (english, "The card 101 is active"),
            (english, "The card 101 is inactive"),
            (english + ["The card 101 is inactive.", "The terminal 202 is active."], "The card 101 is open"),
            (["(The card 101 is active and valid) or (The terminal 202 is active).", "The terminal 202 is inactive."], "not (The card 101 is active and valid)"),
            (portuguese, "O cartão 101 está ativo"),
            (portuguese, "O cartão 101 não está ativo"),
        ][index]
        return {"profile": "fast", "reference_time": "2026-12-02T00:00:00Z", "questions": {"q": {"type": "noul", "proposition": claim}}, "evidence": [{"id": f"r{i}", "source_type": "document", "uri": f"https://internal.example/r{i}", "excerpt": excerpt, "trust_tier": "verified_internal", "subject_id": "acct_42", "published_at": "2026-12-01T10:00:00Z", "retrieved_at": "2026-12-01T10:05:00Z", "valid_from": "2026-01-01T00:00:00Z", "valid_until": "2026-12-31T23:59:59Z"} for i, excerpt in enumerate(records)]}

    def test_actual_rust_exports(self):
        for fixture in self.fixtures:
            with self.subTest(proposition=fixture["proposition"]):
                result = verify(fixture["answer"], fixture["proposition"])
                self.assertEqual(result, verify(fixture["answer"], fixture["proposition"], strict_language=True))
                self.assertGreater(result["assignments_checked"], 0)
                if fixture["answer"]["answer"] is None:
                    self.assertEqual(result["selected_models"], 0)
                else:
                    self.assertGreater(result["complete_models"], 0)

    def test_reject_tampering_and_countermodels(self):
        for fixture in self.fixtures:
            claim = fixture["proposition"]
            for variant in range(8):
                with self.subTest(claim=claim, variant=variant):
                    answer = copy.deepcopy(fixture["answer"])
                    proof = answer.get("joint_proof")
                    result = proof if proof is not None else answer["joint_conflict"]
                    cert = result["logical_certificate"]
                    if variant == 0:
                        cert["proposition"] += " changed"
                    elif variant == 1:
                        cert["bindings"][0]["excerpt_sha256"] = "0" * 64
                    elif variant == 2:
                        cert["formulas"]["query"] = [0]
                    elif variant == 3:
                        cert["formulas"]["records"][0] = [1, "and"]
                    elif variant == 4:
                        # Every selected formula becomes a tautology. A
                        # contingent query has a countermodel; a conflict
                        # acquires a satisfying assignment.
                        cert["formulas"]["records"] = [[1, -1, "or"] for _ in cert["bindings"]]
                    elif variant == 5:
                        answer["action_authorized"] = True
                    elif variant == 6:
                        cert["selected_count"] = True
                    else:
                        result.pop("logical_certificate")
                    with self.assertRaises(ValueError):
                        verify(answer, claim)

    def test_inconsistent_premises_cannot_prove_boolean(self):
        fixture = self.fixtures[0]
        answer = copy.deepcopy(fixture["answer"])
        cert = answer["joint_proof"]["logical_certificate"]
        cert["formulas"]["records"][0] = [1, -1, "and"]
        with self.assertRaisesRegex(ValueError, "inconsistent premises"):
            verify(answer, fixture["proposition"])

    def test_coherent_formalization_forgery(self):
        fixture = self.fixtures[0]
        for variant in range(4):
            answer = copy.deepcopy(fixture["answer"])
            proof = answer["joint_proof"]
            cert = proof["logical_certificate"]
            formulas = cert["formulas"]
            if variant == 0:
                # Rename the atom in all formulas without changing truth tables.
                formulas["atoms"][0]["subject"][-1] = "999"
            elif variant == 1:
                # Invent a stronger premise that forces the same conclusion.
                formulas["records"][0] = formulas["query"].copy()
            elif variant == 2:
                # Change a source excerpt and its hash together; the formula
                # remains logically valid but no longer describes the text.
                citation = proof["premises"][0]
                citation["matched_excerpt"] = "The terminal 999 is offline."
                digest = hashlib.sha256(citation["matched_excerpt"].encode()).hexdigest()
                citation["sha256"] = digest
                cert["bindings"][0]["source_sha256"] = digest
                cert["bindings"][0]["excerpt_sha256"] = digest
            else:
                # Query changed to a tautology, leaving original claim string.
                formulas["query"] = [1, -1, "or"]
            verify(answer, fixture["proposition"])
            with self.subTest(variant=variant), self.assertRaisesRegex(ValueError, "independent translation"):
                verify(answer, fixture["proposition"], strict_language=True)

    def test_restricted_bilingual_grammar(self):
        key = (("cartao", "101"), "ativo", "inativo")
        valid = (("cartao", "101"), "valido", "invalido")
        self.assertEqual(parse("O cartão 101 está ativo ou válido"), [(key, True), (valid, True), "or"])
        self.assertEqual(parse("O cartão 101 não está ativo"), [(key, False)])
        self.assertEqual(parse("não (O cartão 101 está ativo e válido)"), [(key, True), (valid, True), "and", "not"])
        formulas = {"atoms": [{"subject": ["cartao", "101"], "positive": "ativo", "negative": "inativo"}, {"subject": ["cartao", "101"], "positive": "valido", "negative": "invalido"}], "query": [1], "records": [[1, 2, "or"], [-2]]}
        verify_translation(formulas, "O cartão 101 está ativo", ["O cartão 101 está ativo ou válido.", "O cartão 101 está inválido."])
        for text in ["The card is active", "The card 101 might be active", "The card 101 is not active and valid", "The card 101 is active or not valid", "The card 101 is active and valid or open", "The card 101 is active or", "The card 101 is active if valid", "O cartão 101 é ativo", "The card 101 is active (", "The card 101 is active?", "The card 101 is active or The terminal 202 is valid or open"]:
            with self.subTest(text=text), self.assertRaises(ValueError):
                parse(text)

    def test_original_requests_bind_all_exports(self):
        for i, fixture in enumerate(self.fixtures):
            request = self.original_request(i)
            with self.subTest(i=i):
                self.assertEqual(verify(fixture["answer"], fixture["proposition"], strict_language=True), verify(fixture["answer"], fixture["proposition"], source_request=request, expected_question="q"))
                request["evidence"].reverse()
                verify(fixture["answer"], fixture["proposition"], source_request=request)

    def test_original_request_rejects_coherent_source_and_formula_forgery(self):
        fixture = self.fixtures[0]
        answer = copy.deepcopy(fixture["answer"])
        proof = answer["joint_proof"]
        cert = proof["logical_certificate"]
        index = next(i for i, record in enumerate(proof["premises"]) if record["evidence_id"] == "r0")
        citation = proof["premises"][index]
        citation["matched_excerpt"] = "The card 101 is active."
        digest = hashlib.sha256(citation["matched_excerpt"].encode()).hexdigest()
        citation["sha256"] = digest
        cert["bindings"][index].update(source_sha256=digest, excerpt_sha256=digest)
        cert["formulas"]["records"][index] = cert["formulas"]["query"].copy()
        # The fabricated source and its formula are now consistent, and even
        # independent language verification alone accepts the altered proof.
        verify(answer, fixture["proposition"], strict_language=True)
        with self.assertRaisesRegex(ValueError, "original source bytes mismatch"):
            verify(answer, fixture["proposition"], source_request=self.original_request(0))

    def test_original_request_rejects_omission_and_metadata_changes(self):
        fixture = self.fixtures[2]
        for variant in range(10):
            request = self.original_request(2)
            answer = copy.deepcopy(fixture["answer"])
            if variant == 0:
                # Omit irrelevant context from the certificate; the resulting
                # conflict is still mathematically and linguistically valid.
                result = answer["joint_conflict"]
                cert = result["logical_certificate"]
                self.assertEqual(len(result["checked_context"]), 1)
                self.assertEqual(cert["bindings"][-1]["evidence_id"], "r3")
                self.assertEqual(cert["formulas"]["atoms"][-1]["subject"], ["terminal", "202"])
                result["checked_context"].clear()
                cert["bindings"].pop()
                cert["formulas"]["records"].pop()
                cert["formulas"]["atoms"].pop()
                verify(answer, fixture["proposition"], strict_language=True)
            elif variant == 1:
                request["evidence"].append(copy.deepcopy(request["evidence"][0]))
            elif variant == 2:
                request["evidence"][0]["excerpt"] += " "
            elif variant == 3:
                request["evidence"][0]["sha256"] = "0" * 64
            elif variant == 4:
                request["evidence"][0]["text"] = request["evidence"][0]["excerpt"]
            elif variant == 5:
                request["evidence"][0]["uri"] = "https://other.example"
            elif variant == 6:
                request["evidence"][0]["trust_tier"] = "unverified"
            elif variant == 7:
                request["questions"]["q"]["proposition"] = "The card 101 is closed"
            elif variant == 8:
                request["evidence"][0]["supersedes"] = "r3"
            else:
                answer["question_id"] = "other"
            with self.subTest(variant=variant), self.assertRaises(ValueError):
                verify(answer, fixture["proposition"], source_request=request, expected_question="q")

    def test_request_byte_pin_and_ambiguous_json(self):
        request = self.original_request(0)
        raw = json.dumps(request, ensure_ascii=False).encode("utf-8")
        digest = hashlib.sha256(raw).hexdigest()
        self.assertEqual(load_source_request(raw, digest), (request, digest))
        with self.assertRaisesRegex(ValueError, "pinned request digest mismatch"):
            load_source_request(raw + b" ", digest)
        for malformed in [b'{"evidence":[],"evidence":[]}', b'{"questions":{"q":{"type":"noul","type":"choice"}}}', b'{"x":NaN}']:
            with self.subTest(malformed=malformed), self.assertRaises(ValueError):
                load_json_bytes(malformed)

    def test_independent_temporal_scope_rejects_forgery(self):
        # A certificate can remain mathematically and linguistically correct
        # while its declared source validity is false.
        for index in (0, 2):
            fixture = self.fixtures[index]
            for variant in range(12):
                request = self.original_request(index)
                answer = copy.deepcopy(fixture["answer"])
                result = answer.get("joint_proof") or answer["joint_conflict"]
                if variant == 0:
                    request["evidence"][0]["valid_from"] = "2026-12-02T00:00:00.000000001Z"
                elif variant == 1:
                    request["evidence"][0]["valid_until"] = "2026-12-01T23:59:59.999999999Z"
                elif variant == 2:
                    request["evidence"][0]["published_at"] = "2026-12-02T00:00:00.000000001Z"
                elif variant == 3:
                    request["evidence"][0]["retrieved_at"] = "2026-12-02T00:00:00.000000001Z"
                elif variant == 4:
                    request["evidence"][0].pop("valid_from")
                elif variant == 5:
                    request.pop("reference_time")
                elif variant == 6:
                    request["max_evidence_age_secs"] = 50399
                elif variant == 7:
                    result["temporal_scope"]["valid_until_epoch"] += 1
                elif variant == 8:
                    result["temporal_scope"] = {"basis": "untimed"}
                elif variant == 9:
                    result.pop("temporal_scope")
                elif variant == 10:
                    result["temporal_scope"]["reference_epoch"] = float(result["temporal_scope"]["reference_epoch"])
                else:
                    request["evidence"][0]["valid_from"] = "2026-02-30"
                verify(answer, fixture["proposition"], strict_language=True)
                with self.subTest(index=index, variant=variant), self.assertRaises(ValueError):
                    verify(answer, fixture["proposition"], source_request=request)

    def test_exact_temporal_boundaries_and_untimed_assumptions(self):
        request = {"reference_time": "1970-01-01T00:01:40.500000001Z", "max_evidence_age_secs": 1, "evidence": [
            {"valid_from": "unix:1", "valid_until": "1970-01-01T00:01:40.500000001Z", "published_at": "1970-01-01T00:01:39.500000001Z"},
            {"valid_from": "1970-01-01T03:01:40.500000001+03:00", "valid_until": "unix:200", "retrieved_at": "1970-01-01T00:01:39.500000001Z"},
        ]}
        result = {"temporal_scope": {"basis": "explicit_validity", "reference_epoch": 100, "valid_from_epoch": 100, "valid_until_epoch": 100, "reference_nanos": 500000001, "valid_from_nanos": 500000001, "valid_until_nanos": 500000001}}
        verify_temporal_scope(request, result)
        for field, value in [("published_at", "1970-01-01T00:01:39.500000000Z"), ("valid_until", "1970-01-01T00:01:40.500000000Z")]:
            changed = copy.deepcopy(request)
            changed["evidence"][0][field] = value
            with self.assertRaises(ValueError):
                verify_temporal_scope(changed, result)
        request = {"evidence": [{}, {}]}
        verify_temporal_scope(request, {"temporal_scope": {"basis": "untimed"}})
        request["max_evidence_age_secs"] = 100
        with self.assertRaises(ValueError):
            verify_temporal_scope(request, {"temporal_scope": {"basis": "untimed"}})
        self.assertEqual(parse_instant("1969-12-31T23:59:59.999999999Z"), -1)
        self.assertEqual(parse_instant("unix:-9223372036854775808"), -(1 << 63) * 10**9)
        self.assertEqual(parse_instant("unix:9223372036854775807"), ((1 << 63) - 1) * 10**9)
        self.assertEqual(parse_instant("2000-02-29"), 951782400 * 10**9)
        for invalid in ["1900-02-29", "2026-12-01T12:00:60Z", "2026-12-01T12:00:00.0000000001Z", "2026-12-01T12:00:00", "2026-12-01T12:00:00+24:00", "unix:9223372036854775808"]:
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                parse_instant(invalid)

    def test_source_request_cli_and_pin(self):
        fixture = self.fixtures[0]
        script = Path(__file__).with_name("verify_logical_certificate.py")
        with tempfile.TemporaryDirectory() as directory:
            response_path = Path(directory) / "response.json"
            request_path = Path(directory) / "request.json"
            response_path.write_text(json.dumps({"answers": {"q": fixture["answer"]}}), encoding="utf-8")
            raw = json.dumps(self.original_request(0)).encode("utf-8")
            request_path.write_bytes(raw)
            digest = hashlib.sha256(raw).hexdigest()
            base = [sys.executable, str(script), str(response_path), "--question", "q", "--proposition", fixture["proposition"]]
            for flags, language, sources, pinned in [
                ([], False, False, False),
                (["--strict-language"], True, False, False),
                (["--source-request", str(request_path)], True, True, False),
                (["--source-request", str(request_path), "--source-request-sha256", digest], True, True, True),
            ]:
                result = subprocess.run(base + flags, capture_output=True, text=True, check=True)
                report = json.loads(result.stdout)
                self.assertTrue(report["verified_formal_consequence"])
                self.assertIs(report["verified_language_translation"], language)
                self.assertIs(report["verified_submitted_source_set"], sources)
                self.assertIs(report["verified_declared_temporal_scope"], sources)
                self.assertIs(report["verified_pinned_request_digest"], pinned)
                self.assertEqual(report["source_request_sha256"], digest if sources else None)
            for flags in [["--source-request-sha256", digest], ["--source-request", str(request_path), "--source-request-sha256", "0" * 64]]:
                result = subprocess.run(base + flags, capture_output=True, text=True)
                self.assertEqual(result.returncode, 1)
                self.assertTrue(result.stderr.startswith("INVALID:"))
            request_path.write_bytes(b"null")
            result = subprocess.run(base + ["--source-request", str(request_path)], capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            response_path.write_bytes(b'{"answers":{},"answers":{}}')
            result = subprocess.run(base, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)


if __name__ == "__main__":
    unittest.main()
