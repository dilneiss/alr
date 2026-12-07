"""C102 regression tests for the Score wire-compatibility diagnostic."""
import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import v9_9_3_score_integrity_c102 as diagnostic


class ScoreIntegrityTests(unittest.TestCase):
    def fixture(self):
        item = {"id":"fixture","family":"service","questions":{"s":{"type":"score","criteria":{
            "min":0,"max":10,"levels":["unavailable",{"description":"partial","value":2},"complete"]}}},
            "gold":{"s":{"gold_answer":2}}}
        answer = {"status":"resolved","answer":2.4,"score_details":{"level":1},"probabilities":{"0":.1,"1":.825,"2":.075}}
        old = {"records":[{"scenario_id":"fixture","response":{"answers":{"s":answer},
            "canonical_probability_trace":{"s":{"probabilities":answer["probabilities"]}}}}]}
        new = copy.deepcopy(old)
        new["records"][0]["response"]["answers"]["s"]["score_details"]["level_value"]=2
        return [item],old,new

    def test_ordinal_value_does_not_substitute_exact_accuracy(self):
        items,old,new=self.fixture()
        report=diagnostic.compare(items,old,new)
        self.assertEqual(report["unchanged_answers"],1)
        self.assertEqual(report["counts"]["exact_correct"],0)
        self.assertEqual(report["counts"]["modal_correct"],1)
        self.assertEqual(report["counts"]["modal_correct_exact_wrong"],1)

    def test_incorrect_anchor_and_probability_drift_rejected(self):
        items,old,new=self.fixture()
        wrong=copy.deepcopy(new)
        wrong["records"][0]["response"]["answers"]["s"]["score_details"]["level_value"]=5
        with self.assertRaisesRegex(ValueError,"numeric anchor"):
            diagnostic.compare(items,old,wrong)
        new["records"][0]["response"]["canonical_probability_trace"]["s"]["probabilities"]={}
        with self.assertRaisesRegex(ValueError,"probability drift"):
            diagnostic.compare(items,old,new)

    def test_abstained_answer_cannot_publish_anchor(self):
        items,old,new=self.fixture()
        new["records"][0]["response"]["answers"]["s"]["status"]="abstained"
        with self.assertRaisesRegex(ValueError,"anchor on abstention"):
            diagnostic.compare(items,old,new)

    def test_descending_scale_anchor_is_not_level_index(self):
        q={"type":"score","criteria":{"min":1,"max":9,"direction":"descending","levels":["high","mid","low"]}}
        self.assertEqual([diagnostic.score_anchor(q,i) for i in range(3)],[9,5,1])


if __name__=="__main__":
    unittest.main()
