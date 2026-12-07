import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_fact_alignment import TRAIN,HOLD,contrast_inventory,score_rows


class FactAlignmentTests(unittest.TestCase):
    def test_disjoint_families_and_separate_labels(self):
        tr=contrast_inventory(TRAIN);held=contrast_inventory(HOLD)
        self.assertEqual((len(tr),len(held)),(120,60))
        self.assertFalse({r['family'] for r in tr}&{r['family'] for r in held})
        self.assertFalse({r['context'] for r in tr}&{r['context'] for r in held})
        self.assertEqual({(r['aligned'],r['factual']) for r in tr},{(True,True),(False,True),(True,False),(False,False)})

    def test_both_heads_required_and_nonfinite_rejected(self):
        r=contrast_inventory(TRAIN)[:1]
        self.assertEqual(score_rows(r,[dict(alignment_logit=1.,factuality_logit=-1.)])['valid_accepted'],0)
        with self.assertRaisesRegex(ValueError,'Invalid logits'):score_rows(r,[dict(alignment_logit=float('nan'),factuality_logit=1.)])


if __name__=='__main__':unittest.main()
