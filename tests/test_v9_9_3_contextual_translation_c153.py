import sys
import unittest
from pathlib import Path
import numpy as np
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_contextual_translation_c153 import fused,row_result,summarize

class ContextualTranslationTests(unittest.TestCase):
    def test_constant_lexical_is_neutral(self):
        self.assertEqual(row_result([.1,.2],[1.,1.],1)["fusion"],1)

    def test_constant_both_abstain(self):
        self.assertIsNone(row_result([1.,1.],[0.,0.],0)["fusion"])

    def test_invalid_scores_fail_closed(self):
        for a,b in (([1,2],[1]),([1,2],[float("nan"),1])):
            with self.assertRaises(ValueError):fused(a,b)

    def test_paired_change_counts(self):
        m=summarize([dict(gold=0,direct=1,translation=0,fusion=0),dict(gold=1,direct=1,translation=0,fusion=0)])
        self.assertEqual((m["rescued"],m["regressed"],m["fusion"]),(1,1,1))

if __name__=="__main__":
    unittest.main()
