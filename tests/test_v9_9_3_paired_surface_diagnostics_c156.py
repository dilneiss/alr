import sys
import unittest
from pathlib import Path
import numpy as np
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_paired_surface_diagnostics_c156 import rank, geometry, paired_row, summarize

class PairedSurfaceTests(unittest.TestCase):
    def test_ties_conservative(self):
        self.assertEqual(rank([1,1,0],0),2)
        self.assertIsNone(paired_row([1,1],[1,1],0)["predictions"]["mean"])
    def test_geometry_cross_confusion(self):
        r=geometry(np.eye(2),np.eye(2)[::-1])
        self.assertTrue(all(x["margin"]<0 for x in r))
    def test_pair_inventory(self):
        rows=[paired_row([2,1],[1,2],0),paired_row([1,2],[2,1],0)]
        m=summarize(rows)
        self.assertEqual((m["primary_only"],m["paraphrase_only"],m["both_correct"],m["neither_correct"]),(1,1,0,0))
        self.assertEqual(m["either_top3"],2)
    def test_invalid_shapes_rejected(self):
        with self.assertRaises(ValueError):paired_row([1,2],[1],0)
        with self.assertRaises(ValueError):rank([0,float("nan")],0)

if __name__=="__main__":unittest.main()
