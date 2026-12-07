import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_merge_factual_relations import select_trial


class MergeTests(unittest.TestCase):
    def test_training_retention_constraint_and_deterministic_tie_break(self):
        rows=[dict(alpha=0.,correct=10,original_correct_retention=1.),dict(alpha=.125,correct=12,original_correct_retention=.99),dict(alpha=.25,correct=12,original_correct_retention=1.),dict(alpha=1.,correct=20,original_correct_retention=.98)]
        self.assertEqual(select_trial(rows)['alpha'],.125)
        with self.assertRaisesRegex(ValueError,'No retained'):select_trial(rows[-1:])


if __name__=='__main__':unittest.main()
