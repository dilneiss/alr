import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_score_distribution_diagnostics import analyze


class ScoreDistributionTests(unittest.TestCase):
    def fixture(self):
        return {'candidate_binding_verified':True,'observations':{'D01':[{'id':'q','question_id':'quality','primitive':'score','gold_answer':1,'answer':0.9,'correct':False,'status':'resolved'}],'D08':[{'id':'q','raw_probabilities':{'0':.1,'1':.9},'reported_probabilities':{'0':.1,'1':.9},'reported_status':'resolved'}]}}

    def test_modal_match_is_not_exact_match(self):
        r=analyze(self.fixture())['summary'];self.assertEqual(r['exact_correct'],0);self.assertEqual(r['modal_correct'],1);self.assertEqual(r['modal_correct_but_exact_wrong'],1);self.assertAlmostEqual(r['accepted_rps'],.01)

    def test_rejects_probability_drift_or_wrong_expectation(self):
        f=self.fixture();bad=copy.deepcopy(f);bad['observations']['D08'][0]['reported_probabilities']['0']=.2
        with self.assertRaisesRegex(ValueError,'drift'):analyze(bad)
        f['observations']['D01'][0]['answer']=1
        with self.assertRaisesRegex(ValueError,'expectation'):analyze(f)


if __name__=='__main__':unittest.main()
