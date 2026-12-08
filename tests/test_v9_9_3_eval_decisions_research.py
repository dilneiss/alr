"""Fail-closed research evaluation and strict wire JSON controls."""
import copy
import hashlib
import json
import subprocess
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_eval_decisions_research as evaluator


class ResearchScoringTests(unittest.TestCase):
    def setUp(self):
        self.digest = "a" * 64
        self.item = {"id": "case", "path": Path("request.json"),
                     "questions": {"q": {"type": "noul"}},
                     "gold": {"q": {"gold_answer": True, "gold_polarity": {"e": "supporting"}, "decisive_evidence": ["e"]}},
                     "evidence": {"e": {"excerpt": "The sensor is active."}}}
        self.response = {"candidate_sha256": self.digest, "research_only": True,
                         "production_activation": False, "capability_grants": [], "action_authorized": False,
                         "actual_specialists": {"q": {"loaded_semantic_sha256": self.digest, "capability": "noul", "specialist": "test"}},
                         "answers": {"q": {"state": "TRUE", "status": "resolved", "decision_strategy": "test", "action_authorized": False,
                                            "citations": [{"evidence_id": "e", "polarity": "supporting", "matched_excerpt": "The sensor is active.", "sha256": hashlib.sha256(b"The sensor is active.").hexdigest()}]}}}

    def score(self, response):
        return evaluator.score([self.item], [{"scenario_id": "case", "ok": True, "response": response}], self.digest)

    def test_bound_response_is_scored(self):
        result = self.score(self.response)
        self.assertTrue(result["candidate_binding_verified"])
        self.assertEqual((result["questions"], result["correct_answers"], result["exact_grounded_citations"], result["decisive_evidence_slots_recalled"]), (1, 1, 1, 1))

    def test_decisive_summary_distinguishes_partial_slot_recall(self):
        self.item['evidence']['other'] = {'excerpt': 'The sensor inspection is complete.'}
        self.item['gold']['q']['decisive_evidence'].append('other')
        result = self.score(self.response)
        self.assertEqual(result['decisive_evidence_slots'], 2)
        self.assertEqual(result['decisive_evidence_slots_recalled'], 1)
        self.assertEqual(result['decisive_questions'], 1)
        self.assertEqual(result['decisive_recalled'], 0)
        self.assertEqual(evaluator.decisive_summary(result), 'decisive_slots=1/2 decisive_questions_fully_recalled=0/1')

    def test_unbound_or_unauthorized_response_is_never_scored(self):
        for field, value in (("candidate_sha256", "b" * 64), ("action_authorized", True), ("capability_grants", ["noul"]), ("production_activation", True)):
            with self.subTest(field=field):
                response = copy.deepcopy(self.response)
                response[field] = value
                result = self.score(response)
                self.assertFalse(result["candidate_binding_verified"])
                self.assertTrue(result["failures"])
                self.assertEqual(result["questions"], 0)
                self.assertEqual(result["correct_answers"], 0)
                self.assertIsNone(result["answer_accuracy"])
                self.assertTrue(all(not rows for rows in result["observations"].values()))

    def test_loaded_specialist_mismatch_excludes_whole_scenario(self):
        response = copy.deepcopy(self.response)
        response["actual_specialists"]["q"]["loaded_semantic_sha256"] = "b" * 64
        result = self.score(response)
        self.assertFalse(result["candidate_binding_verified"])
        self.assertEqual(result["questions"], 0)
        self.assertEqual(result["citations"], 0)

    def test_non_object_response_is_rejected(self):
        for response in (None, [], True, "invalid"):
            self.assertFalse(self.score(response)["candidate_binding_verified"])
            self.assertEqual(self.score(response)["questions"], 0)

    def test_strict_wire_json(self):
        for raw in ('{"a":1,"a":2}', '{"a":NaN}', '{"a":Infinity}', '{"a":-Infinity}'):
            with self.subTest(raw=raw), patch.object(evaluator.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, raw, "")):
                self.assertFalse(evaluator.run_scenario(Path("alr"), self.item, Path("candidate"))["ok"])
        with patch.object(evaluator.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, json.dumps(self.response), "")):
            self.assertTrue(evaluator.run_scenario(Path("alr"), self.item, Path("candidate"))["ok"])


if __name__ == "__main__":
    unittest.main()
