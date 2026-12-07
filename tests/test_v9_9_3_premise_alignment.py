import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_premise_alignment import training,cases,compare


class PremiseAlignmentTests(unittest.TestCase):
    def test_supervision_and_holdout_inventory(self):
        fit=training(); rows=cases()
        self.assertEqual(Counter(x['label'] for x in fit),{'support':32,'refute':32,'unrelated':96})
        self.assertEqual(Counter(r['partition'] for r in rows),{'control':256,'fresh':420,'report':288})
        self.assertFalse({x['family'] for x in fit}&{r['family'] for r in rows})
        self.assertEqual(len({(x['proposition'],x['opposite'],x['evidence']) for x in fit}),len(fit))

    def test_recovery_never_cancels_individual_regression(self):
        old=[dict(id='a',choice_correct=True,wrong_choice=False,correct_resolution=True),dict(id='b',choice_correct=False,wrong_choice=True,correct_resolution=False)]
        new=[dict(id='a',choice_correct=False,wrong_choice=True,correct_resolution=False),dict(id='b',choice_correct=True,wrong_choice=False,correct_resolution=True)]
        self.assertEqual(compare(old,new),dict(recovered=1,regressed=1,new_wrong_choices=1,correct_resolution_gain=0))


if __name__=='__main__':unittest.main()
