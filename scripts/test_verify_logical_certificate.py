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
from verify_certificate_history import verify_history
from certificate_request_signature import DOMAIN, sign_request, verify_request_signature
from certificate_evidence_signature import SCOPE_FIELDS, record_message, sign_evidence, verify_evidence_attestations
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ed25519, ec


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

    def test_compound_equivalence_and_expansion_limit(self):
        for left, right, connector in [
            ("The card 101 is active and valid", "The terminal 202 is online or open", "if and only if"),
            ("O cartão 101 está ativo e válido", "O terminal 202 está ativo ou aberto", "se e somente se"),
        ]:
            a, b = parse(left), parse(right)
            result = parse(f"({left}) {connector} ({right})")
            self.assertEqual(result, a + ["not"] + b + ["or"] + b + ["not"] + a + ["or", "and"])
            self.assertEqual(len(result), 17)
        atom = "The card 101 is active"
        nested, size = atom, 1
        for _ in range(6):
            nested = f"({nested}) if and only if ({atom})"
            size = 2 * (size + 1) + 5
            self.assertEqual(len(parse(nested)), size)
        with self.assertRaises(ValueError):
            parse(f"({nested}) if and only if ({atom})")

    def test_necessary_sufficient_and_equivalent_conditions(self):
        for a, b, necessary, sufficient, equivalence in [
            ("The card 101 is active", "The terminal 202 is online", "only if", "if", "if and only if"),
            ("O cartão 101 está ativo", "O terminal 202 está válido", "somente se", "se", "se e somente se"),
        ]:
            forward = parse(a) + ["not"] + parse(b) + ["or"]
            reverse = parse(b) + ["not"] + parse(a) + ["or"]
            self.assertEqual(parse(f"({a}) {necessary} ({b})"), forward)
            self.assertEqual(parse(f"({a}) {sufficient} ({b})"), reverse)
            self.assertEqual(parse(f"({a}) {equivalence} ({b})"), forward + reverse + ["and"])
            for invalid in [f"({a}) {necessary} {b}", f"({a}) {equivalence} ({b}) or ({a})", f"({a}) ) {necessary} ({b})"]:
                with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                    parse(invalid)
        formulas = {"atoms": [{"subject": ["card", "101"], "positive": "active", "negative": "inactive"}, {"subject": ["terminal", "202"], "positive": "online", "negative": "offline"}], "query": [2], "records": [[1, "not", 2, "or"], [1]]}
        verify_translation(formulas, "The terminal 202 is online", ["(The card 101 is active) only if (The terminal 202 is online).", "The card 101 is active."])
        with self.assertRaisesRegex(ValueError, "independent translation record mismatch"):
            verify_translation(formulas, "The terminal 202 is online", ["(The card 101 is active) if (The terminal 202 is online).", "The card 101 is active."])

    def test_explicit_grouped_conditionals(self):
        for prefix, connector, antecedent, consequent in [
            ("If", "then", "The card 101 is active", "The terminal 202 is online"),
            ("Se", "então", "O cartão 101 está ativo", "O terminal 202 está válido"),
        ]:
            rule = f"{prefix} ({antecedent}) {connector} ({consequent})"
            self.assertEqual(parse(rule), parse(antecedent) + ["not"] + parse(consequent) + ["or"])
            for malformed in [f"{prefix} ({antecedent}) {connector} {consequent}", f"{rule} or ({antecedent})", f"{prefix} () {connector} ({consequent})"]:
                with self.subTest(malformed=malformed), self.assertRaises(ValueError):
                    parse(malformed)
        formulas = {"atoms": [{"subject": ["card", "101"], "positive": "active", "negative": "inactive"}, {"subject": ["terminal", "202"], "positive": "online", "negative": "offline"}], "query": [2], "records": [[1, "not", 2, "or"], [1]]}
        verify_translation(formulas, "The terminal 202 is online", ["If (The card 101 is active) then (The terminal 202 is online).", "The card 101 is active."])
        with self.assertRaisesRegex(ValueError, "independent translation record mismatch"):
            verify_translation(formulas, "The terminal 202 is online", ["If (The terminal 202 is online) then (The card 101 is active).", "The card 101 is active."])

    def test_explicit_natural_group_negation(self):
        for prefix, atom_a, atom_b in [
            ("It is not true that", "The card 101 is active", "The card 101 is valid"),
            ("Não é verdade que", "O cartão 101 está ativo", "O cartão 101 está válido"),
        ]:
            for connector, operator in [("and", "and"), ("or", "or")] if prefix.startswith("It") else [("e", "and"), ("ou", "or")]:
                formula = f"{prefix} ({atom_a} {connector} {atom_b})"
                self.assertEqual(parse(formula), parse(atom_a) + parse(atom_b) + [operator, "not"])
                self.assertEqual(parse(f"{prefix} ({formula})"), parse(formula) + ["not"])
                with self.assertRaises(ValueError):
                    parse(f"{prefix} ({atom_a}) {connector} ({atom_b})")
            with self.assertRaises(ValueError):
                parse(f"{prefix} ({atom_a}")
        atoms = [{"subject": ["card", "101"], "positive": "active", "negative": "inactive"}, {"subject": ["card", "101"], "positive": "valid", "negative": "invalid"}]
        formulas = {"atoms": atoms, "query": [-1], "records": [[1, 2, "and", "not"], [2]]}
        verify_translation(formulas, "The card 101 is inactive", ["It is not true that (The card 101 is active and valid).", "The card 101 is valid."])
        with self.assertRaisesRegex(ValueError, "independent translation record mismatch"):
            verify_translation(formulas, "The card 101 is inactive", ["It is not true that (The card 101 is active or valid).", "The card 101 is valid."])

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
                self.assertIs(report["verified_replacement_history"], sources)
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

    def test_actual_replacement_exports_and_forged_history(self):
        path = Path(__file__).resolve().parents[1] / "docs/decisions/replacement-certificate-fixtures.json"
        fixtures = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(len(fixtures), 2)
        for fixture in fixtures:
            claim = fixture["proposition"]
            verify(fixture["answer"], claim, source_request=fixture["request"])
            reversed_request = copy.deepcopy(fixture["request"])
            reversed_request["evidence"].reverse()
            verify(fixture["answer"], claim, source_request=reversed_request)
            for variant in range(14):
                answer = copy.deepcopy(fixture["answer"])
                request = copy.deepcopy(fixture["request"])
                result = answer.get("joint_proof") or answer["joint_conflict"]
                old = next(record for record in request["evidence"] if record["id"] == "old")
                new = next(record for record in request["evidence"] if record["id"] == "new")
                witness = next(w for w in result["replacement_context"] if w["record"]["id"] == "old")
                if variant == 0:
                    result["replacement_context"].clear()
                elif variant == 1:
                    witness.pop("superseded_by")
                elif variant == 2:
                    witness["record"]["sha256"] = "0" * 64
                elif variant == 3:
                    old["excerpt"] = "The card 102 is valid."
                elif variant == 4:
                    old["trust_tier"] = "unverified"
                elif variant == 5:
                    old["uri"] = "https://foreign.example"
                elif variant == 6:
                    old["subject_id"] = "foreign"
                elif variant == 7:
                    old["supersedes"] = "new"
                elif variant == 8:
                    fork = copy.deepcopy(new)
                    fork["id"] = "fork"
                    request["evidence"].append(fork)
                elif variant == 9:
                    new["supersedes"] = "missing"
                elif variant == 10:
                    new["retrieved_at"] = "2026-12-02T00:00:00.000000001Z"
                elif variant == 11:
                    old["published_at"] = new["published_at"]
                elif variant == 12:
                    old["excerpt"] = "The card 101 is valid or active."
                else:
                    request["subject"] = {"id": "foreign"}
                verify(answer, claim, strict_language=True)
                with self.subTest(claim=claim, variant=variant), self.assertRaises(ValueError):
                    verify(answer, claim, source_request=request)

    def test_replacement_chain_exact_activation(self):
        records = {}
        for i, (identifier, text) in enumerate([("v1", "The card 101 is valid."), ("v2", "The card 101 is invalid."), ("v3", "The card 101 is valid.")]):
            record = {"id": identifier, "excerpt": text, "sha256": hashlib.sha256(text.encode()).hexdigest(), "source_type": "document", "uri": "https://internal.example/card101", "subject_id": "card101", "trust_tier": "verified_internal", "valid_from": f"unix:{10 + i * 10}", "valid_until": "unix:100", "published_at": f"unix:{10 + i * 10}", "retrieved_at": f"unix:{10 + i * 10}"}
            if i:
                record["supersedes"] = f"v{i}"
            records[identifier] = record
        records["v3"]["retrieved_at"] = "1970-01-01T00:00:30.000000001Z"
        records["v3"]["valid_until"] = "unix:40"
        for instant, retired in [("unix:19", {}), ("unix:20", {"v1": "v2"}), ("unix:30", {"v1": "v2"}), ("1970-01-01T00:00:30.000000001Z", {"v1": "v2", "v2": "v3"}), ("unix:41", {"v1": "v2", "v2": "v3"})]:
            witnesses = [{"record": record, **({"superseded_by": retired[identifier]} if identifier in retired else {})} for identifier, record in sorted(records.items())] if retired else []
            self.assertEqual(verify_history(records, {"replacement_context": witnesses}, instant), set(retired))
        with self.assertRaisesRegex(ValueError, "witness mismatch"):
            verify_history(records, {"replacement_context": []}, "unix:41")

    def test_detached_signature_exact_bytes_and_domain(self):
        private = ed25519.Ed25519PrivateKey.generate()
        private_pem = private.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
        public_pem = private.public_key().public_bytes(serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        fingerprint = hashlib.sha256(private.public_key().public_bytes_raw()).hexdigest()
        raw = json.dumps(self.original_request(4), ensure_ascii=False).encode("utf-8")
        signature = sign_request(raw, private_pem)
        self.assertEqual(signature, private.sign(DOMAIN + raw))
        self.assertEqual(verify_request_signature(raw, signature, public_pem), fingerprint)
        encrypted = private.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.BestAvailableEncryption(b"test-password"))
        self.assertEqual(sign_request(raw, encrypted, b"test-password"), signature)
        with self.assertRaises(ValueError):
            sign_request(raw, encrypted, b"wrong-password")
        other = ed25519.Ed25519PrivateKey.generate().public_key().public_bytes(serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        wrong_type = ec.generate_private_key(ec.SECP256R1()).public_key().public_bytes(serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo)
        changed = self.original_request(4)
        changed["evidence"][0]["excerpt"] = "O cartão 101 está ativo."
        changed["evidence"][0]["sha256"] = hashlib.sha256(changed["evidence"][0]["excerpt"].encode()).hexdigest()
        for request_bytes, sig, key in [
            (raw + b" ", signature, public_pem),
            (json.dumps(changed, ensure_ascii=False).encode(), signature, public_pem),
            (raw, private.sign(raw), public_pem),
            (raw, private.sign(b"ALR\x00other-protocol\x00" + raw), public_pem),
            (raw, signature, other),
            (raw, signature, wrong_type),
            (raw, signature[:-1], public_pem),
            (raw, signature + b"x", public_pem),
            (raw, bytes([signature[0] ^ 1]) + signature[1:], public_pem),
            (raw, signature, b"invalid key"),
        ]:
            with self.subTest(length=len(sig), key_length=len(key)), self.assertRaises(ValueError):
                verify_request_signature(request_bytes, sig, key)

    @staticmethod
    def signed_evidence(request):
        bundle = {"format": "alr_evidence_ed25519_v1", "signatures": {}}
        registry = {"format": "alr_evidence_trust_v1", "keys": {}}
        secrets = {}
        for record in request["evidence"]:
            key = ed25519.Ed25519PrivateKey.generate()
            private_pem = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
            entry = sign_evidence(record, private_pem)
            fingerprint = entry["key_sha256"]
            bundle["signatures"][record["id"]] = entry
            registry["keys"][fingerprint] = {"public_key_hex": key.public_key().public_bytes_raw().hex(), "scopes": [{field: record[field] for field in SCOPE_FIELDS}]}
            secrets[record["id"]] = private_pem
        return bundle, registry, secrets

    def test_individual_evidence_signatures_and_scope(self):
        request = self.original_request(4)
        bundle, registry, secrets = self.signed_evidence(request)
        self.assertEqual(verify_evidence_attestations(request, bundle, registry)["verified_evidence_signature_count"], 2)
        reversed_request = copy.deepcopy(request)
        reversed_request["evidence"].reverse()
        self.assertEqual(verify_evidence_attestations(reversed_request, bundle, registry), verify_evidence_attestations(request, bundle, registry))
        self.assertEqual(record_message(request["evidence"][0]), record_message(dict(reversed(list(request["evidence"][0].items())))))
        for variant in range(15):
            changed, signatures, trust = copy.deepcopy(request), copy.deepcopy(bundle), copy.deepcopy(registry)
            record = changed["evidence"][0]
            entry = signatures["signatures"]["r0"]
            fingerprint = entry["key_sha256"]
            if variant == 0:
                record["excerpt"] = "O cartão 101 está ativo."
                record["sha256"] = hashlib.sha256(record["excerpt"].encode()).hexdigest()
            elif variant in (1, 2, 3, 4):
                field, value = [("uri", "https://foreign.example"), ("subject_id", "foreign"), ("source_type", "email"), ("trust_tier", "trusted_external")][variant - 1]
                record[field] = value
                # A cryptographically valid signature cannot enlarge scope.
                signatures["signatures"]["r0"] = sign_evidence(record, secrets["r0"])
            elif variant == 5:
                record["valid_until"] = "unix:1"
            elif variant == 6:
                record["supersedes"] = "r1"
            elif variant == 7:
                signatures["signatures"].pop("r0")
            elif variant == 8:
                signatures["signatures"]["extra"] = copy.deepcopy(entry)
            elif variant == 9:
                signatures["signatures"]["r0"] = signatures["signatures"]["r1"]
            elif variant == 10:
                trust["keys"].pop(fingerprint)
            elif variant == 11:
                trust["keys"][fingerprint]["public_key_hex"] = "00" * 32
            elif variant == 12:
                entry["signature_hex"] = sign_request(record_message(record), secrets["r0"]).hex()
            elif variant == 13:
                record["unknown"] = "unsupported"
            else:
                record["retrieved_at"] = None
            with self.subTest(variant=variant), self.assertRaises(ValueError):
                verify_evidence_attestations(changed, signatures, trust)

    def test_signed_evidence_history_and_cli(self):
        path = Path(__file__).resolve().parents[1] / "docs/decisions/replacement-certificate-fixtures.json"
        for fixture in json.loads(path.read_text(encoding="utf-8")):
            request = fixture["request"]
            bundle, registry, secrets = self.signed_evidence(request)
            self.assertEqual(verify_evidence_attestations(request, bundle, registry)["verified_evidence_signature_count"], len(request["evidence"]))
            verify(fixture["answer"], fixture["proposition"], source_request=request)
            omitted = copy.deepcopy(bundle)
            omitted["signatures"].pop("old")
            with self.assertRaisesRegex(ValueError, "coverage mismatch"):
                verify_evidence_attestations(request, omitted, registry)
            with tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                source, response, sigfile, trustfile = (root / name for name in ("request.json", "response.json", "signatures.json", "registry.json"))
                source.write_text(json.dumps(request), encoding="utf-8")
                response.write_text(json.dumps({"answers": {"q": fixture["answer"]}}), encoding="utf-8")
                sigfile.write_text(json.dumps(bundle), encoding="utf-8")
                trustfile.write_text(json.dumps(registry), encoding="utf-8")
                base = [sys.executable, str(Path(__file__).with_name("verify_logical_certificate.py")), str(response), "--question", "q", "--proposition", fixture["proposition"], "--source-request", str(source)]
                flags = ["--evidence-signatures", str(sigfile), "--evidence-trust-registry", str(trustfile)]
                report = json.loads(subprocess.run(base + flags, capture_output=True, text=True, check=True).stdout)
                self.assertTrue(report["verified_evidence_signatures"])
                self.assertFalse(report["verified_request_signature"])
                self.assertEqual(report["verified_evidence_signature_count"], len(request["evidence"]))
                self.assertEqual(subprocess.run(base + flags[:2], capture_output=True).returncode, 1)
                sigfile.write_text(json.dumps(omitted), encoding="utf-8")
                self.assertEqual(subprocess.run(base + flags, capture_output=True).returncode, 1)
                private, output = root / "test-private.pem", root / "single.json"
                private.write_bytes(secrets["old"])
                cmd = [sys.executable, str(Path(__file__).with_name("sign_certificate_evidence.py")), str(source), "--evidence-id", "old", "--private-key", str(private), "--signature-out", str(output)]
                subprocess.run(cmd, capture_output=True, check=True)
                self.assertEqual(json.loads(output.read_text(encoding="utf-8"))["signatures"], {"old": bundle["signatures"]["old"]})
                self.assertEqual(subprocess.run(cmd, capture_output=True).returncode, 1)

    @staticmethod
    def lifecycle_registry(registry):
        registry = copy.deepcopy(registry)
        registry["format"] = "alr_evidence_trust_v2"
        for entry in registry["keys"].values():
            entry.update(not_before="2026-12-01T00:00:00Z", not_after="2027-01-01T00:00:00Z", revoked_at=None)
        return registry

    def test_key_lifecycle_exact_boundaries_and_no_downgrade(self):
        request = self.original_request(0)
        bundle, legacy, _ = self.signed_evidence(request)
        registry = self.lifecycle_registry(legacy)
        key = bundle["signatures"]["r0"]["key_sha256"]
        at = "2026-12-07T00:00:00.000000001Z"
        def verify_at(changed, when=at):
            return verify_evidence_attestations(request, bundle, changed, verification_time=when)
        self.assertFalse(verify_evidence_attestations(request, bundle, legacy)["verified_evidence_key_lifecycle"])
        result = verify_at(registry)
        self.assertTrue(result["verified_evidence_key_lifecycle"])
        self.assertEqual(result["evidence_key_verification_time"], at)
        for field, value, passes in [
            ("not_before", "2026-12-07T00:00:00.000000001Z", True),
            ("not_before", "2026-12-07T00:00:00.000000002Z", False),
            ("not_after", "2026-12-07T00:00:00.000000002Z", True),
            ("not_after", "2026-12-07T00:00:00.000000001Z", False),
            ("revoked_at", "2026-12-06T21:00:00.000000002-03:00", True),
            ("revoked_at", "2026-12-06T21:00:00.000000001-03:00", False),
            ("revoked_at", "2026-11-01T00:00:00Z", False),
            ("not_after", "2026-12-01T00:00:00Z", False),
            ("not_after", "2026-11-01T00:00:00Z", False),
            ("not_before", None, False),
            ("revoked_at", "not a timestamp", False),
        ]:
            changed = copy.deepcopy(registry)
            changed["keys"][key][field] = value
            with self.subTest(field=field, value=value):
                if passes:
                    self.assertTrue(verify_at(changed)["verified_evidence_key_lifecycle"])
                else:
                    with self.assertRaises(ValueError):
                        verify_at(changed)
        for changed, when in [(registry, None), (legacy, at), (registry, ""), (registry, "2026-12-07T00:00:00"), (registry, "2027-01-01T00:00:00Z")]:
            with self.subTest(when=when), self.assertRaises(ValueError):
                verify_at(changed, when)
        changed = copy.deepcopy(registry)
        changed["keys"][key].pop("revoked_at")
        with self.assertRaises(ValueError):
            verify_at(changed)

    def test_key_rotation_requires_current_authority_for_retired_evidence(self):
        path = Path(__file__).resolve().parents[1] / "docs/decisions/replacement-certificate-fixtures.json"
        fixture = json.loads(path.read_text(encoding="utf-8"))[0]
        request = fixture["request"]
        bundle, legacy, _ = self.signed_evidence(request)
        registry = self.lifecycle_registry(legacy)
        at = "2026-12-07T00:00:00Z"
        old_fingerprint = bundle["signatures"]["old"]["key_sha256"]
        registry["keys"][old_fingerprint]["revoked_at"] = at
        # The old record predates revocation and is retired, but its signature
        # remains mandatory for a trustworthy reconstruction of history.
        with self.assertRaisesRegex(ValueError, "inactive, expired or revoked"):
            verify_evidence_attestations(request, bundle, registry, verification_time=at)
        old = next(record for record in request["evidence"] if record["id"] == "old")
        replacement = ed25519.Ed25519PrivateKey.generate()
        private = replacement.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
        signature = sign_evidence(old, private)
        fingerprint = signature["key_sha256"]
        registry["keys"][fingerprint] = {"public_key_hex": replacement.public_key().public_bytes_raw().hex(), "scopes": [{field: old[field] for field in SCOPE_FIELDS}], "not_before": at, "not_after": "2027-02-01T00:00:00Z", "revoked_at": None}
        bundle["signatures"]["old"] = signature
        result = verify_evidence_attestations(request, bundle, registry, verification_time=at)
        self.assertNotIn(old_fingerprint, result["evidence_signer_key_sha256"])
        self.assertIn(fingerprint, result["evidence_signer_key_sha256"])
        verify(fixture["answer"], fixture["proposition"], source_request=request)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, response, sigfile, trustfile = (root / name for name in ("request.json", "response.json", "signatures.json", "registry.json"))
            source.write_text(json.dumps(request), encoding="utf-8")
            response.write_text(json.dumps({"answers": {"q": fixture["answer"]}}), encoding="utf-8")
            sigfile.write_text(json.dumps(bundle), encoding="utf-8")
            trustfile.write_text(json.dumps(registry), encoding="utf-8")
            base = [sys.executable, str(Path(__file__).with_name("verify_logical_certificate.py")), str(response), "--question", "q", "--proposition", fixture["proposition"]]
            flags = ["--source-request", str(source), "--evidence-signatures", str(sigfile), "--evidence-trust-registry", str(trustfile)]
            timed = ["--evidence-key-verification-time", at]
            result = json.loads(subprocess.run(base + flags + timed, capture_output=True, text=True, check=True).stdout)
            self.assertTrue(result["verified_evidence_key_lifecycle"])
            self.assertEqual(result["evidence_key_verification_time"], at)
            for invalid in [base + flags, base + timed]:
                result = subprocess.run(invalid, capture_output=True, text=True)
                self.assertEqual(result.returncode, 1)
                self.assertEqual(result.stdout, "")
            trustfile.write_text(json.dumps(legacy), encoding="utf-8")
            result = subprocess.run(base + flags + timed, capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertEqual(result.stdout, "")

    def test_signed_request_cli_end_to_end(self):
        script = Path(__file__).with_name("verify_logical_certificate.py")
        signer = Path(__file__).with_name("sign_certificate_request.py")
        private = ed25519.Ed25519PrivateKey.generate()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            secret, public = root / "secret.pem", root / "public.pem"
            secret.write_bytes(private.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
            public.write_bytes(private.public_key().public_bytes(serialization.Encoding.PEM, serialization.PublicFormat.SubjectPublicKeyInfo))
            path, response, signature = root / "request.json", root / "response.json", root / "request.sig"
            fixture = self.fixtures[0]
            raw = json.dumps(self.original_request(0), ensure_ascii=False).encode("utf-8")
            path.write_bytes(raw)
            response.write_text(json.dumps({"answers": {"q": fixture["answer"]}}), encoding="utf-8")
            sign_cmd = [sys.executable, str(signer), str(path), "--private-key", str(secret), "--signature-out", str(signature)]
            subprocess.run(sign_cmd, capture_output=True, check=True)
            initial = signature.read_bytes()
            self.assertEqual(len(initial), 64)
            self.assertEqual(subprocess.run(sign_cmd, capture_output=True).returncode, 1)
            self.assertEqual(signature.read_bytes(), initial)
            base = [sys.executable, str(script), str(response), "--question", "q", "--proposition", fixture["proposition"]]
            source = ["--source-request", str(path)]
            sig = ["--source-request-signature", str(signature)]
            key = ["--trusted-public-key", str(public)]
            for flags, expected in [(source, False), (source + sig + key, True), (source + sig + key + ["--source-request-sha256", hashlib.sha256(raw).hexdigest()], True)]:
                out = subprocess.run(base + flags, capture_output=True, text=True, check=True)
                report = json.loads(out.stdout)
                self.assertIs(report["verified_request_signature"], expected)
                self.assertEqual(report["signer_key_sha256"], hashlib.sha256(private.public_key().public_bytes_raw()).hexdigest() if expected else None)
                self.assertTrue(report["verified_submitted_source_set"])
            for flags in [sig + key, source + sig, source + key, source + sig + key + ["--source-request-sha256", "0" * 64]]:
                out = subprocess.run(base + flags, capture_output=True, text=True)
                self.assertEqual(out.returncode, 1)
                self.assertEqual(out.stdout, "")
            path.write_bytes(raw + b" ")
            out = subprocess.run(base + source + sig + key, capture_output=True, text=True)
            self.assertEqual(out.returncode, 1)
            self.assertIn("signature verification failed", out.stderr)
            # Even a valid signature does not bypass logical/source checks.
            altered = self.original_request(0)
            altered["evidence"][0]["excerpt"] = "The card 101 is inactive."
            altered_bytes = json.dumps(altered).encode()
            path.write_bytes(altered_bytes)
            signature.write_bytes(private.sign(DOMAIN + altered_bytes))
            out = subprocess.run(base + source + sig + key, capture_output=True, text=True)
            self.assertEqual(out.returncode, 1)
            self.assertIn("original source bytes mismatch", out.stderr)
            # Signed malformed JSON cannot be treated as a successful check.
            malformed = b'{"evidence":[],"evidence":[],"questions":{}}'
            path.write_bytes(malformed)
            signature.write_bytes(private.sign(DOMAIN + malformed))
            out = subprocess.run(base + source + sig + key, capture_output=True, text=True)
            self.assertEqual(out.returncode, 1)
            self.assertIn("duplicate JSON key", out.stderr)


if __name__ == "__main__":
    unittest.main()
