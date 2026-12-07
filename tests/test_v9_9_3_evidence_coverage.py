import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_evidence_coverage import retrieval_training,cases,expected_record,choice_observation


class CoverageTests(unittest.TestCase):
    def test_inventory_and_hard_negatives(self):
        fit=retrieval_training();rows=cases()
        self.assertEqual(Counter(x['label'] for x in fit),{'support':24,'refute':24,'unrelated':72})
        self.assertEqual(Counter(x['partition'] for x in rows),{'control':256,'fresh':420,'report':288,'coverage_report':288})
        self.assertFalse({x['family'] for x in fit}&{r['family'] for r in rows})
        self.assertEqual(len({(x['proposition'],x['opposite'],x['evidence']) for x in fit}),len(fit))

    def test_veto_not_credited_as_correct_resolution(self):
        base=dict(expected_choice='first',actual_choice='first',choice_correct=True,wrong_choice=False,correct_resolution=True)
        self.assertFalse(choice_observation(base,None)['choice_correct'])
        self.assertFalse(choice_observation(base,None)['correct_resolution'])

    def test_record_gold_distinguishes_relevance_from_polarity(self):
        r=dict(contrasts=[dict(proposition='first'),dict(proposition='second')])
        self.assertEqual(expected_record(r,'text_a_no'),('first','false'))
        self.assertEqual(expected_record(r,'b_yes'),('second','true'))
        self.assertEqual(expected_record(r,'b_neutral'),(None,None))


if __name__=='__main__':unittest.main()
