import sys
import unittest
from pathlib import Path

import torch
from torch.nn import functional as F

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_contextual_screen_c132 import Adapter, DIM, screen


class ContextualScreenTests(unittest.TestCase):
    def test_initial_adapter_is_identity(self):
        x=F.normalize(torch.randn(4,DIM),dim=-1)
        self.assertTrue(torch.allclose(Adapter()(x),x,atol=1e-6))

    def test_teacher_requires_every_view(self):
        views={str(i):dict(total=100,frozen_correct=70,adapted_correct=91) for i in range(4)}
        self.assertTrue(screen(views)['teacher_eligible'])
        views['0']['adapted_correct']=89
        self.assertFalse(screen(views)['teacher_eligible'])
        views['0'].update(frozen_correct=95,adapted_correct=91)
        self.assertFalse(screen(views)['teacher_eligible'])

    def test_incomplete_views_rejected(self):
        with self.assertRaisesRegex(ValueError,'missing calibration'):
            screen({})
