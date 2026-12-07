import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_build_evidence import payload_digest
from v9_9_3_support_review_c124 import task_payload, validate_review


class SupportReviewTests(unittest.TestCase):
    def setUp(self):
        payload = {"question": {"type": "noul"}, "response": {"answer": True, "status": "resolved"}}
        digest = payload_digest(payload)
        self.packet = {"tasks": [dict(task_id="task", payload_sha256=digest, **payload)]}
        self.ledger = {"task": dict(id="q", payload_sha256=digest, resolved=True, cited_evidence_ids=["e"])}
        self.review = dict(schema=1, packet_sha256=payload_digest(self.packet), reviewer_id="test-fixture",
                           human_review_attested=True, rows=[dict(task_id="task", payload_sha256=digest,
                           support="undetermined", rationale="Fixture: insufficient evidence")])

    def test_undetermined_not_coerced_to_gold(self):
        rows = validate_review(self.packet, self.ledger, self.review)
        self.assertEqual(rows[0]["support"], "undetermined")
        self.assertNotIn("gold_supported", rows[0])

    def test_no_gold_or_model_confidence_in_payload(self):
        req = dict(questions={"q": {"type": "noul"}}, evidence=[])
        answer = dict(answer=True, status="resolved", confidence=0.99, gold_answer=False, correct=False)
        self.assertEqual(task_payload(req, "q", answer)["response"], dict(answer=True, status="resolved"))

    def test_missing_duplicate_and_stale_reviews_rejected(self):
        for mutation in ("missing", "duplicate", "stale", "no_attestation"):
            review = copy.deepcopy(self.review)
            if mutation == "missing": review["rows"] = []
            elif mutation == "duplicate": review["rows"] *= 2
            elif mutation == "stale": review["rows"][0]["payload_sha256"] = "wrong"
            else: review["human_review_attested"] = False
            with self.subTest(mutation=mutation), self.assertRaises(ValueError):
                validate_review(self.packet, self.ledger, review)

    def test_unresolved_label_not_applicable(self):
        self.ledger["task"]["resolved"] = False
        with self.assertRaisesRegex(ValueError, "invalid support label"):
            validate_review(self.packet, self.ledger, self.review)
        self.review["rows"][0]["support"] = "not_applicable"
        self.assertEqual(validate_review(self.packet, self.ledger, self.review)[0]["support"], "not_applicable")
