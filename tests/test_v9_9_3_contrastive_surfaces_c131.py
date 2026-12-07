import sys
import unittest
from pathlib import Path

import torch
from torch.nn import functional as F

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_contrastive_surfaces_c131 import contrastive_loss, Features, Projection, WIDTH, DIM


class ContrastiveSurfacesTests(unittest.TestCase):
    def test_correct_alignment_beats_swapped_paraphrases(self):
        x=torch.eye(3)
        gold=torch.arange(3)
        allowed=torch.ones((3,3),dtype=torch.bool)
        good=contrastive_loss(x,x,x,gold,allowed)
        bad=contrastive_loss(x,x,x.roll(1,0),gold,allowed)
        self.assertLess(float(good),float(bad))

    def test_cross_domain_logits_cannot_change_query_loss(self):
        query=torch.tensor([[1.,0.]])
        primary=torch.tensor([[1.,0.],[0.,1.]])
        allowed=torch.tensor([[True,False]])
        gold=torch.tensor([0])
        first=contrastive_loss(query,primary,primary,gold,allowed)
        second=contrastive_loss(query,primary.flip(0),primary.flip(0),gold,allowed)
        self.assertEqual(float(first),float(second))

    def test_encoder_fit_does_not_update_on_transform(self):
        f=Features().fit(['card payment','delivery confirmation'])
        prior=f.idf.idf_.copy()
        x=f.encode(['unseen wording','other query'])
        self.assertEqual(tuple(x.shape),(2,WIDTH))
        self.assertTrue((prior==f.idf.idf_).all())
        model=Projection()
        z=model(x)
        self.assertEqual(tuple(z.shape),(2,DIM))
        self.assertTrue(torch.isfinite(z).all())
        self.assertTrue(torch.allclose(z.norm(dim=-1),torch.ones(2),atol=1e-5))
