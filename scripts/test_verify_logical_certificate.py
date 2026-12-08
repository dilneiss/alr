import copy
import hashlib
import json
from pathlib import Path
import unittest

from verify_logical_certificate import verify
from verify_binary_language import parse, verify_translation


class PortableCertificateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = Path(__file__).resolve().parents[1] / "docs/decisions/logical-certificate-fixtures.json"
        cls.fixtures = json.loads(path.read_text(encoding="utf-8"))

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


if __name__ == "__main__":
    unittest.main()
