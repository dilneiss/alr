import sys
import unittest
from pathlib import Path
import torch
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_subword_context_c160 import Encoder,encode,pair_loss,BUCKETS,MAX_TOKENS,MAX_SUBWORDS

class SubwordContextTests(unittest.TestCase):
    def test_deterministic_bounded_tokenization(self):
        a=encode(["Café 123","word "*100])
        self.assertEqual(tuple(a.shape),(2,MAX_TOKENS,MAX_SUBWORDS))
        self.assertTrue(torch.equal(a,encode(["CAFÉ 123","word "*100])))
        self.assertTrue(bool((a<BUCKETS).all()))
    def test_empty_is_neutral(self):
        self.assertTrue(torch.equal(Encoder()(encode([""])),torch.zeros(1,48)))
    def test_nonempty_unit_norm(self):
        x=Encoder()(encode(["bank card","refund"]))
        torch.testing.assert_close(x.norm(dim=1),torch.ones(2))
    def test_disallowed_target_rejected(self):
        q=torch.eye(2)
        with self.assertRaises(ValueError):pair_loss(q,q,q,torch.tensor([0,1]),~torch.eye(2,dtype=torch.bool))

if __name__=="__main__":unittest.main()
