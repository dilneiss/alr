import sys
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_native_background_c158 import rerank

class NativeBackgroundTests(unittest.TestCase):
    def test_native_order_preserved_as_shortlist(self):
        self.assertEqual(rerank([.8,.9,.7,.99],[1,0,2,3],[.7,.8,.1,-100],[.1]*4),(2,"corrected"))
    def test_boundary_tie_retains_native_top1(self):
        self.assertEqual(rerank([.9,.8,.7,.7],[1,0,2,3],[0]*4,[1]*4),(1,"boundary_tie"))
    def test_reject_duplicate_native_indices(self):
        with self.assertRaises(ValueError):rerank([1,2,3,4],[0,0,2,3],[0]*4,[1]*4)
    def test_corrected_tie_unresolved(self):
        self.assertEqual(rerank([4,3,2,1],[0,1,2,3],[4,3,2,1],[1]*4),(None,"corrected"))

if __name__=="__main__":unittest.main()
