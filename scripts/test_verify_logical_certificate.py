import copy
import json
from pathlib import Path
import unittest

from verify_logical_certificate import verify


class PortableCertificateTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        path = Path(__file__).resolve().parents[1] / "docs/decisions/logical-certificate-fixtures.json"
        cls.fixtures = json.loads(path.read_text(encoding="utf-8"))

    def test_actual_rust_exports(self):
        for fixture in self.fixtures:
            with self.subTest(proposition=fixture["proposition"]):
                result = verify(fixture["answer"], fixture["proposition"])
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


if __name__ == "__main__":
    unittest.main()
