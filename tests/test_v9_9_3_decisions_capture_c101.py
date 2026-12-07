"""C101 source-bound Decisions producer regression tests."""
import copy
import hashlib
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_capture_decisions_c101 as c101


class DecisionsCaptureTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.binary = self.root / "alr.exe"
        self.candidate = self.root / "model.alrsr1"
        self.request = self.root / "request.json"
        for p in (self.binary, self.candidate, self.request):
            p.write_bytes(b"test")
        self.snapshot = "c"*64
        self.candidate_sha = c101.sha(self.candidate)
        self.item = dict(id="case",path=self.request,questions={"q":{"type":"choice"}},
                         evidence={"e":{"excerpt":"fact"}},gold={"q":{"gold_answer":"a"}})
        self.record = dict(scenario_id="case",ok=True,exit_code=0,
                           argv=[str(self.binary.resolve()),"decisions","--input",
                                 str(self.request.resolve()),"--research-artifact",str(self.candidate.resolve())],
                           response={"candidate_sha256":self.candidate_sha,
                                     "compiled_source_snapshot":self.snapshot,
                                     "research_request_sha256":c101.sha(self.request),
                                     "research_only":True,"production_activation":False,
                                     "capability_grants":[],"action_authorized":False,
                                     "actual_specialists":{"q":{"loaded_semantic_sha256":self.candidate_sha,
                                                                "capability":"choice","specialist":"test"}},
                                     "answers":{"q":{"decision_strategy":"test","action_authorized":False}},
                                     "canonical_probability_trace":{"q":{}}})
        self.scored = {"candidate_binding_verified":True,"failures":[],"questions":240,
                       "observations":{g:[{"id":"q"}] for g in c101.GATES}}
        self.report=dict(schema=1,stage="c101_source_bound_decisions",development_only=True,
                         formal_qualification=False,promotion_eligible=False,
                         candidate=c101.pin(self.root,self.candidate),
                         executable=c101.pin(self.root,self.binary),
                         compiled_source_snapshot=self.snapshot,source_snapshot_at_execution=self.snapshot,
                         inputs={"fixture":"digest"},records=[self.record],regression=self.scored)

    def check(self, record):
        with patch.object(c101,"score",return_value=self.scored):
            return c101.check_results([self.item],[record],self.candidate_sha,self.snapshot,
                                      self.binary,self.candidate)

    def test_valid_result(self):
        self.assertEqual(self.check(self.record),self.scored)

    def test_wrong_source_request_or_model_rejected(self):
        for field in ("compiled_source_snapshot","research_request_sha256","candidate_sha256"):
            r=copy.deepcopy(self.record);r["response"][field]="wrong"
            with self.subTest(field=field),self.assertRaises(ValueError):
                self.check(r)

    def test_incomplete_process_and_trace_rejected(self):
        for key,value in (("exit_code",1),("argv",[]),("scenario_id","other")):
            r=copy.deepcopy(self.record);r[key]=value
            with self.subTest(key=key),self.assertRaises(ValueError):self.check(r)
        r=copy.deepcopy(self.record);r["response"]["canonical_probability_trace"]={}
        with self.assertRaisesRegex(ValueError,"trace"):self.check(r)

    def test_duplicate_citations_or_authorization_rejected(self):
        r=copy.deepcopy(self.record);r["response"]["answers"]["q"]["citations"]=[{"evidence_id":"e"}]*2
        with self.assertRaisesRegex(ValueError,"citation inventory"):self.check(r)
        r=copy.deepcopy(self.record);r["response"]["answers"]["q"]["action_authorized"]=True
        with self.assertRaisesRegex(ValueError,"binding"):self.check(r)

    def test_malformed_citation_shape_rejected(self):
        r=copy.deepcopy(self.record);r["response"]["answers"]["q"]["citations"]=["e"]
        with self.assertRaisesRegex(ValueError,"citation shape"):self.check(r)

    def test_capture_rejects_changed_producer_or_derived_observations(self):
        with patch.object(c101,"inventory",return_value=([self.item],{"fixture":"digest"})),patch.object(c101,"score",return_value=self.scored):
            self.assertEqual(c101.validate_capture(self.root,self.report,self.candidate,self.binary,self.snapshot),self.scored["observations"])
            r=copy.deepcopy(self.report);r["regression"]["questions"]=239
            with self.assertRaisesRegex(ValueError,"derived"):c101.validate_capture(self.root,r,self.candidate,self.binary,self.snapshot)
            r=copy.deepcopy(self.report);r["inputs"]={}
            with self.assertRaisesRegex(ValueError,"corpus"):c101.validate_capture(self.root,r,self.candidate,self.binary,self.snapshot)
            self.binary.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError,"producer identity"):c101.validate_capture(self.root,self.report,self.candidate,self.binary,self.snapshot)


if __name__=="__main__":
    unittest.main()
