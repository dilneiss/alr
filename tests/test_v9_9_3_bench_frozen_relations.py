import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_bench_frozen_relations_c76 import metrics, parity


class FrozenRelationBenchTests(unittest.TestCase):
    def test_binary_none_is_not_three_way_neutral(self):
        rows=[dict(source='assin2',gold='non_entailment',group=None)]*2
        observations=[dict(probs=[0.1,0.8,0.1]),dict(probs=[0.1,0.1,0.8])]
        result=metrics(rows,observations,'probs')['assin2']
        self.assertEqual(result['correct'],2)
        self.assertEqual(result['confusion']['non_entailment']['non_entailment'],2)

    def test_exclusion_stays_in_denominator_and_breaks_group(self):
        rows=[dict(source='snli',gold=gold,group='g') for gold in ('entailment','neutral','contradiction')]
        observations=[dict(probs=[1,0,0]),dict(excluded='empty_or_over_budget'),dict(probs=[0,0,1])]
        result=metrics(rows,observations,'probs')['snli']
        self.assertEqual((result['rows'],result['correct'],result['excluded'],result['complete_groups'],result['total_groups']),(3,2,1,0,1))

    def test_parity_checks_exclusion_and_label_flip(self):
        a=[dict(id='x',probs=[0.51,0.49,0],legacy=[1,0,0])]
        b=[dict(id='x',probs=[0.49,0.51,0],legacy=[1,0,0])]
        self.assertEqual(parity(a,b)['factual_argmax_changes'],1)
        self.assertAlmostEqual(parity(a,b)['max_probability_delta'],0.02)
        with self.assertRaises(ValueError): parity(a,[dict(id='x',excluded='empty_or_over_budget')])
