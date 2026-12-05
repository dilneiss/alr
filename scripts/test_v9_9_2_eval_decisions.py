"""Focused fail-closed Decisions corpus and response checks."""

import copy
import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import v9_9_2_eval_decisions as evaluator


class DecisionsEvaluatorTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.regression = evaluator.load_inventory("regression", evaluator.MANIFESTS["regression"])
        cls.heldout = evaluator.load_inventory("heldout", evaluator.MANIFESTS["heldout"])

    def test_real_inventory_and_gold_counts(self):
        self.assertEqual((len(self.regression), sum(len(s["questions"]) for s in self.regression)), (48, 240))
        self.assertEqual((len(self.heldout), sum(len(s["questions"]) for s in self.heldout)), (3, 12))
        self.assertEqual(sum(len(s["evidence"]) for s in self.regression), 204)
        self.assertEqual(sum(len(s["evidence"]) for s in self.heldout), 16)

    def test_empty_and_duplicate_inventory_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "manifest.json"
            original = evaluator.load_json(evaluator.MANIFESTS["heldout"])
            for scenarios in ([], [original["scenarios"][0]] * 3):
                broken = copy.deepcopy(original)
                broken["scenarios"] = scenarios
                path.write_text(json.dumps(broken), encoding="utf-8")
                with self.assertRaises(ValueError):
                    evaluator.load_inventory("heldout", path)

    def test_missing_gold_and_bad_digest_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "manifest.json"
            original = evaluator.load_json(evaluator.MANIFESTS["heldout"])
            for field in ("gold", "request_sha256"):
                broken = copy.deepcopy(original)
                broken["scenarios"][0][field] = "missing.json" if field == "gold" else "0" * 64
                path.write_text(json.dumps(broken), encoding="utf-8")
                with self.assertRaises(ValueError):
                    evaluator.load_inventory("heldout", path)

    def test_per_question_answers_and_all_citation_polarities(self):
        scenario = self.heldout[0]
        answers = {}
        for qid, question in scenario["questions"].items():
            gold = scenario["gold"][qid]
            answer = gold["gold_answer"]
            strategy = {"choice": "semantic_v95_choice",
                        "noul": "structural_evidence_semantic_v93",
                        "score": "semantic_v95_score"}[question["type"]]
            entry = {"action_authorized": False, "citations": [], "decision_strategy": strategy}
            if question["type"] == "noul":
                entry["state"] = "TRUE" if answer is True else "FALSE" if answer is False else "UNKNOWN"
            else:
                entry["answer"] = answer
            for ev_id in gold["decisive_evidence"] or [next(iter(scenario["evidence"]))]:
                source = scenario["evidence"][ev_id]
                entry["citations"].append({"evidence_id": ev_id, "polarity": gold["gold_polarity"][ev_id],
                    "matched_excerpt": source["excerpt"], "sha256": hashlib.sha256(source["excerpt"].encode()).hexdigest(),
                    "uri": source.get("uri"), "source_type": source.get("source_type")})
            answers[qid] = entry
        artifact_sha = "a" * 64
        candidate_sha = "d" * 64
        specialists = {qid: {"specialist": answers[qid]["decision_strategy"],
                             "capability": question["type"],
                             "semantic_sha256": candidate_sha,
                             "loaded_semantic_sha256": candidate_sha,
                             "artifact_sha256": artifact_sha, "artifact_generation": 1}
                       for qid, question in scenario["questions"].items()}
        clean = {"scenario_id": scenario["id"], "ok": True,
                 "response": {"candidate_sha256": candidate_sha,
                              "active_artifact_sha256": artifact_sha,
                              "artifact_generation": 1,
                              "actual_specialists": specialists, "answers": answers}}
        metrics = evaluator.score_inventory([scenario], [clean], candidate_sha)
        self.assertTrue(metrics["all_ok"])
        self.assertEqual(metrics["correct_answers"], len(answers))
        self.assertEqual(metrics["decisive_evidence_recall"], 1.0)
        for mutation in ("candidate", "specialist", "missing_specialist", "lexical_fallback",
                         "missing_answer", "missing_citations", "bad_polarity", "bad_digest",
                         "duplicate_citation", "authorization"):
            broken = copy.deepcopy(clean)
            first = next(iter(answers))
            citation = broken["response"]["answers"][first]["citations"][0]
            if mutation == "candidate":
                broken["response"].pop("candidate_sha256")
            elif mutation == "specialist":
                broken["response"]["actual_specialists"][first]["semantic_sha256"] = "0" * 64
            elif mutation == "missing_specialist":
                broken["response"]["actual_specialists"].pop(first)
            elif mutation == "lexical_fallback":
                broken["response"]["answers"][first]["decision_strategy"] = "dynamic_choice_lexical"
                broken["response"]["actual_specialists"][first]["specialist"] = "dynamic_choice_lexical"
                broken["response"]["actual_specialists"][first]["semantic_sha256"] = None
            elif mutation == "missing_answer":
                broken["response"]["answers"].pop(first)
            elif mutation == "missing_citations":
                broken["response"]["answers"][first]["citations"] = []
            elif mutation == "bad_polarity":
                citation["polarity"] = "invented"
            elif mutation == "bad_digest":
                citation["sha256"] = "0" * 64
            elif mutation == "duplicate_citation":
                broken["response"]["answers"][first]["citations"].append(copy.deepcopy(citation))
            else:
                broken["response"]["answers"][first]["action_authorized"] = True
            self.assertFalse(evaluator.score_inventory([scenario], [broken], candidate_sha)["all_ok"], mutation)

    def test_no_empty_result_pass(self):
        with self.assertRaises(ValueError):
            evaluator.score_inventory([], [], "digest")


if __name__ == "__main__":
    unittest.main()
