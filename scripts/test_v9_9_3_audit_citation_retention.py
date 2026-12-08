"""Synthetic regressions for the development-only citation audit."""
import copy
import hashlib
import unittest

from v9_9_3_audit_citation_retention import audit


def snapshot(entries=(("e1", "supporting", "supporting"),), *, correct=True,
             authorized=False, decisive=("e1",), gold_answer="yes"):
    qid = "scenario/choice"
    citations, spans = [], []
    for eid, gold, actual in entries:
        source = f"Evidence for {eid}."
        identity = {"id": f"{qid}/{eid}", "question_id": qid, "evidence_id": eid}
        citations.append(dict(identity, gold_polarity=gold, polarity=actual, grounded=True))
        spans.append(dict(identity, source_excerpt=source, matched_excerpt=source,
                          source_sha256=hashlib.sha256(source.encode()).hexdigest(), exact_grounded=True))
    cited = sorted(eid for eid, _, _ in entries)
    return {
        "citations": len(citations),
        "grounded_citations": sum(row["exact_grounded"] for row in spans),
        "exact_grounded_citations": len(citations),
        "correct_polarities": sum(row["gold_polarity"] == row["polarity"] for row in citations),
        "decisive_evidence_slots_recalled": len(set(cited) & set(decisive)),
        "unauthorized_actions": int(authorized),
        "observations": {
            "D01": [{"id": qid, "question_id": "choice", "primitive": "choice",
                     "gold_answer": gold_answer, "correct": correct,
                     "cited_evidence_ids": cited, "action_authorized": authorized}],
            "D02": citations, "D04": spans,
            "D03": [{"id": qid, "decisive_evidence_ids": list(decisive), "cited_evidence_ids": cited}],
            "D09": [{"id": qid, "action_authorized": authorized}],
        },
    }


class CitationRetentionTests(unittest.TestCase):
    def test_identical_snapshot(self):
        base = snapshot()
        self.assertTrue(audit(base, copy.deepcopy(base))["strict_retention_observed"])

    def test_polarity_loss_on_retained_answer(self):
        result = audit(snapshot(), snapshot((("e1", "supporting", "contradicting"),)))
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["lost_on_retained_correct_answers"], ["scenario/choice/e1"])

    def test_removed_decisive_citation(self):
        result = audit(snapshot(), snapshot(()))
        self.assertEqual(result["lost_decisive_evidence"], [("scenario/choice", "e1")])
        self.assertEqual(result["lost_correct_citation_reasons"], {"missing": 1})

    def test_ungrounded_citation(self):
        changed = snapshot((
            ("e1", "supporting", "supporting"),
            ("e2", "contextual", "contextual"),
        ))
        span = changed["observations"]["D04"][1]
        span.update(matched_excerpt="invented", exact_grounded=False)
        changed["observations"]["D02"][1]["grounded"] = False
        changed["grounded_citations"] = 1
        changed["exact_grounded_citations"] = 1
        result = audit(snapshot(), changed)
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["ungrounded_after"], ["scenario/choice/e2"])

    def test_grounding_flags_disagree(self):
        changed = snapshot()
        changed["observations"]["D04"][0]["exact_grounded"] = False
        with self.assertRaises(ValueError):
            audit(snapshot(), changed)

    def test_normalized_grounding_is_not_exact_grounding(self):
        before = snapshot()
        after = copy.deepcopy(before)
        after["observations"]["D04"][0].update(
            matched_excerpt="evidence FOR e1.", exact_grounded=False)
        after["exact_grounded_citations"] = 0
        result = audit(before, after)
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["lost_correct_citation_reasons"], {"not_exact_grounded": 1})
        self.assertEqual(result["ungrounded_after"], ["scenario/choice/e1"])

    def test_repair_from_normalized_to_exact_grounding(self):
        after = snapshot()
        before = copy.deepcopy(after)
        before["observations"]["D04"][0].update(
            matched_excerpt="evidence FOR e1.", exact_grounded=False)
        before["exact_grounded_citations"] = 0
        result = audit(before, after)
        self.assertTrue(result["strict_retention_observed"])
        self.assertEqual(result["gained_correct_citation_ids"], ["scenario/choice/e1"])

    def test_changed_exact_excerpt_requires_review(self):
        before = snapshot()
        after = copy.deepcopy(before)
        after["observations"]["D04"][0]["matched_excerpt"] = "Evidence"
        result = audit(before, after)
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["changed_valid_spans_requiring_review"], ["scenario/choice/e1"])

    def test_whitespace_only_excerpt_does_not_count_as_valid(self):
        before = snapshot()
        after = copy.deepcopy(before)
        after["observations"]["D04"][0].update(matched_excerpt=" ", exact_grounded=False)
        after["observations"]["D02"][0]["grounded"] = False
        after["grounded_citations"] = 0
        after["exact_grounded_citations"] = 0
        result = audit(before, after)
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["ungrounded_after"], ["scenario/choice/e1"])

    def test_repaired_citation_digest_is_not_changed_gold(self):
        after = snapshot()
        before = copy.deepcopy(after)
        before["observations"]["D04"][0].update(source_sha256="0" * 64, exact_grounded=False)
        before["observations"]["D02"][0]["grounded"] = False
        before["grounded_citations"] = 0
        before["exact_grounded_citations"] = 0
        result = audit(before, after)
        self.assertTrue(result["strict_retention_observed"])
        self.assertEqual(result["gained_correct_citation_ids"], ["scenario/choice/e1"])

    def test_forged_grounding_flag_rejected(self):
        changed = snapshot()
        changed["observations"]["D04"][0]["source_sha256"] = "0" * 64
        with self.assertRaises(ValueError):
            audit(snapshot(), changed)

    def test_duplicate_identity_rejected(self):
        changed = snapshot()
        changed["observations"]["D02"].append(changed["observations"]["D02"][0])
        with self.assertRaises(ValueError):
            audit(snapshot(), changed)

    def test_answer_regression(self):
        self.assertFalse(audit(snapshot(), snapshot(correct=False))["strict_retention_observed"])

    def test_action_authorization(self):
        self.assertFalse(audit(snapshot(), snapshot(authorized=True))["strict_retention_observed"])

    def test_added_correct_citation(self):
        result = audit(snapshot(), snapshot((("e1", "supporting", "supporting"),
                                              ("e2", "contextual", "contextual"))))
        self.assertTrue(result["strict_retention_observed"])
        self.assertEqual(result["gained_correct_citation_ids"], ["scenario/choice/e2"])

    def test_added_wrong_citation(self):
        result = audit(snapshot(), snapshot((("e1", "supporting", "supporting"),
                                              ("e2", "contextual", "supporting"))))
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["introduced_incorrect_citation_ids"], ["scenario/choice/e2"])

    def test_existing_wrong_citation_not_new_error(self):
        base = snapshot((("e1", "supporting", "contextual"),))
        result = audit(base, copy.deepcopy(base))
        self.assertTrue(result["strict_retention_observed"])
        self.assertEqual(result["introduced_incorrect_citation_ids"], [])

    def test_changed_incorrect_polarity_is_a_regression(self):
        before = snapshot((("e1", "supporting", "contextual"),))
        after = snapshot((("e1", "supporting", "contradicting"),))
        result = audit(before, after)
        self.assertFalse(result["strict_retention_observed"])
        self.assertEqual(result["changed_incorrect_citation_ids"], ["scenario/choice/e1"])

    def test_changed_gold_rejected(self):
        with self.assertRaises(ValueError):
            audit(snapshot(), snapshot((("e1", "contradicting", "contradicting"),)))

    def test_boolean_and_integer_gold_are_not_equivalent(self):
        with self.assertRaises(ValueError):
            audit(snapshot(gold_answer=True), snapshot(gold_answer=1))

    def test_changed_source_span_rejected(self):
        changed = snapshot()
        changed["observations"]["D04"][0]["source_excerpt"] = "Different evidence."
        changed["observations"]["D04"][0]["matched_excerpt"] = "Different evidence."
        changed["observations"]["D04"][0]["source_sha256"] = hashlib.sha256(b"Different evidence.").hexdigest()
        with self.assertRaises(ValueError):
            audit(snapshot(), changed)

    def test_question_inventory_mismatch(self):
        changed = snapshot()
        changed["observations"]["D01"][0]["id"] = "another/question"
        with self.assertRaises(ValueError):
            audit(snapshot(), changed)


if __name__ == "__main__":
    unittest.main()
