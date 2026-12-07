import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_surface_diagnostic_c130 import summarize


class SurfaceDiagnosticTests(unittest.TestCase):
    def test_paired_oracles_are_not_top1(self):
        def row(rank, winner):
            return dict(gold='gold', query='q', rank=rank, winner=winner)
        pairs = [(row(1,'gold'),row(3,'other')), (row(6,'other'),row(1,'gold')),
                 (row(2,'other'),row(5,'other')), (row(7,'other'),row(6,'other'))]
        result = summarize(pairs)
        self.assertEqual(result['pairs'],4)
        self.assertEqual(result['primary_only'],1)
        self.assertEqual(result['paraphrase_only'],1)
        self.assertEqual(result['neither_top1'],2)
        self.assertEqual(result['either_top3'],3)
        self.assertEqual(result['both_top3'],1)
        self.assertEqual(result['neither_top5'],1)

    def test_mismatched_identity_rejected(self):
        a = dict(gold='a',query='q',rank=1,winner='a')
        for key in ('gold','query'):
            with self.assertRaisesRegex(ValueError,'identity'):
                summarize([(a,{**a,key:'different'})])
        with self.assertRaisesRegex(ValueError,'empty'):
            summarize([])
