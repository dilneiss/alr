import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_build_evidence import payload_digest
from v9_9_3_review_console_c148 import render, safe_json, validate_packet


class ReviewConsoleTests(unittest.TestCase):
    def packet(self):
        task=dict(subject=None,decision_prompt=None,reference_time=None,max_evidence_age_secs=None,
                  question={"text":"</script><script>alert(1)</script>"},evidence=[],state=None,response={"status":"resolved"})
        task=dict(task_id="a"*64,payload_sha256=payload_digest(task),**task)
        return dict(schema=1,evaluation_only=True,training_approved=False,formal_qualification=False,instructions=["Review"],tasks=[task])

    def test_untrusted_text_cannot_close_script(self):
        packet=self.packet()
        encoded=safe_json(packet)
        self.assertNotIn("<",encoded)
        self.assertEqual(json.loads(encoded),packet)
        page=render(packet,"console.log('test');")
        self.assertNotIn("<script>alert(1)</script>",page)
        self.assertIn("connect-src 'none'",page)

    def test_tampered_payload_rejected(self):
        packet=self.packet()
        packet["tasks"][0]["response"]["status"]="abstained"
        with self.assertRaisesRegex(ValueError,"payload drift"):
            validate_packet(packet)

    def test_private_ledger_and_gold_not_embedded(self):
        packet=self.packet()
        packet["private_ledger"]={}
        with self.assertRaisesRegex(ValueError,"packet scope"):
            validate_packet(packet)
        packet=self.packet()
        packet["tasks"][0]["gold"]=True
        with self.assertRaisesRegex(ValueError,"unexpected task fields"):
            validate_packet(packet)

    def test_duplicate_task_rejected(self):
        packet=self.packet()
        packet["tasks"]*=2
        with self.assertRaisesRegex(ValueError,"task ID"):
            validate_packet(packet)


if __name__=="__main__":
    unittest.main()
