import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_fact_ablation import unseen_contrast,unseen_extraction,check_ablation


class FactAblationTests(unittest.TestCase):
    def test_new_frames_include_direct_observation_controls(self):
        rows=unseen_extraction();self.assertEqual(len(rows),48)
        self.assertEqual(Counter(r['kind'] for r in rows),{'unseen_direct':16,'unseen_nonfactual':32})
        self.assertEqual(len({r['id'] for r in rows}),48)
        pairs=unseen_contrast();self.assertEqual(len(pairs),36)
        self.assertEqual(sum(r['factual'] for r in pairs),12)

    def test_intersection_contract_rejects_inconsistent_joint_veto(self):
        base=dict(id='x',expected={},traces={'obs':{}})
        missing=dict(id='x',expected={},traces={})
        with self.assertRaisesRegex(ValueError,'intersection'):check_ablation([base],{'alignment':[base],'factuality':[missing],'both':[base]})


if __name__=='__main__':unittest.main()
