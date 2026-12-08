import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_support_review_intake_c147 import expected_documents, verify_documents, diagnostic
from v9_9_3_build_evidence import payload_digest


class SupportReviewIntakeTests(unittest.TestCase):
    def setUp(self):
        payload = {"question":"example","response":{"status":"resolved","answer":True}}
        task = dict(task_id="id",payload_sha256=payload_digest(payload),**payload)
        rows = {"id":dict(id="scenario/q",resolved=True,payload_sha256=task["payload_sha256"],cited_evidence_ids=["e"])}
        self.expected = expected_documents([task],rows,"source",{"capture":"hash"},{"request":"hash"})

    def test_canonical_documents_pass(self):
        verify_documents(copy.deepcopy(self.expected),self.expected)

    def test_rehashed_packet_and_ledger_substitution_rejected(self):
        actual = copy.deepcopy(self.expected)
        task = actual[0]["tasks"][0]
        task["response"]["answer"] = False
        task["payload_sha256"] = payload_digest({k:v for k,v in task.items() if k not in ("task_id","payload_sha256")})
        actual[1]["rows"]["id"]["payload_sha256"] = task["payload_sha256"]
        actual[1]["packet_sha256"] = payload_digest(actual[0])
        actual[2]["packet_sha256"] = actual[1]["packet_sha256"]
        actual[2]["rows"][0]["payload_sha256"] = task["payload_sha256"]
        with self.assertRaisesRegex(ValueError,"packet differs"):
            verify_documents(actual,self.expected)

    def test_resolution_and_citation_tampering_rejected(self):
        for name,value in (("resolved",False),("cited_evidence_ids",[]),("id","other")):
            actual = copy.deepcopy(self.expected)
            actual[1]["rows"]["id"][name] = value
            with self.subTest(name=name),self.assertRaisesRegex(ValueError,"private ledger differs"):
                verify_documents(actual,self.expected)

    def test_prelabelled_template_rejected(self):
        actual = copy.deepcopy(self.expected)
        actual[2]["rows"][0]["support"] = "supported"
        with self.assertRaisesRegex(ValueError,"empty template differs"):
            verify_documents(actual,self.expected)

    def test_indeterminate_review_does_not_produce_rate(self):
        result = diagnostic([dict(resolved=True,support="undetermined")])
        self.assertIsNone(result["unsupported_rate"])
        self.assertFalse(result["gate_credit"])

    def test_complete_fixture_rate_is_diagnostic_only(self):
        result = diagnostic([dict(resolved=True,support="unsupported"),dict(resolved=True,support="supported"),dict(resolved=False,support="not_applicable")])
        self.assertEqual(result["unsupported_rate"],.5)
        self.assertFalse(result["independently_authenticated"])
        self.assertFalse(result["gate_credit"])


if __name__ == "__main__":
    unittest.main()
