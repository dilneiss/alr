import unittest

import torch

from v9_9_3_train_relative_ordinal import relative_features, batch_tensors, paired, retention_loss, absolute_relative_features


class RelativeOrdinalTests(unittest.TestCase):
    def test_group_offset_and_candidate_permutation_invariance(self):
        x = torch.arange(12, dtype=torch.float32).reshape(4, 3) / 10
        perm = torch.tensor([2, 0, 3, 1])
        torch.testing.assert_close(relative_features(x + 2), relative_features(x))
        torch.testing.assert_close(relative_features(x[perm]), relative_features(x)[perm])

    def test_ties_and_constant_dimensions_are_finite(self):
        x = torch.ones(4, 45)
        torch.testing.assert_close(relative_features(x), torch.zeros_like(x))

    def test_padding_excludes_absent_levels(self):
        rows = [torch.zeros(2, 45), torch.zeros(4, 45)]
        _, logits, mask, labels = batch_tensors(rows, [{'gold': 1}, {'gold': 3}], torch.zeros(7), 1.)
        self.assertEqual(mask.sum(-1).tolist(), [2, 4])
        self.assertEqual(labels.tolist(), [1, 3])
        self.assertEqual(logits.softmax(-1)[0, 2:].sum().item(), 0.)

    def test_paired_error_regression_is_not_hidden_by_recovery(self):
        before = [dict(index=1, gold=0, modal=1, absolute_error=1.), dict(index=2, gold=1, modal=1, absolute_error=.1)]
        after = [dict(index=1, gold=0, modal=0, absolute_error=.1), dict(index=2, gold=1, modal=0, absolute_error=.2)]
        report = paired(before, after)
        self.assertEqual(report['modal_recovered'], [1])
        self.assertEqual(report['modal_regressed'], [2])
        self.assertEqual(report['error_worsened'], [2])
        with self.assertRaises(ValueError):
            paired(before, after[::-1])

    def test_retention_penalizes_lost_correct_margin_not_wrong_baseline(self):
        base = torch.tensor([[3., 0., 99.], [3., 0., 99.]])
        mask = torch.tensor([[True, True, False], [True, True, False]])
        gold = torch.tensor([0, 1])
        self.assertEqual(retention_loss(base, base, mask, gold).item(), 0.)
        candidate = torch.tensor([[0., 1., 99.], [0., 3., 99.]], requires_grad=True)
        loss = retention_loss(candidate, base, mask, gold)
        self.assertEqual(loss.item(), 4.)
        loss.backward()
        self.assertLess(candidate.grad[0, 0].item(), 0.)
        self.assertEqual(candidate.grad[1].abs().sum().item(), 0.)
        self.assertEqual(candidate.grad[:, 2].abs().sum().item(), 0.)

    def test_retention_no_correct_baseline_is_finite_and_zero(self):
        base = torch.tensor([[2., 0.]])
        self.assertEqual(retention_loss(base, base, torch.ones_like(base, dtype=torch.bool), torch.tensor([1])).item(), 0.)

    def test_absolute_normalization_is_fit_only_on_training_and_masks_padding(self):
        features = [torch.zeros(2, 45), torch.ones(3, 45), torch.full((2, 45), 100.)]
        groups = [{'gold': 0}, {'gold': 0}, {'gold': 0}]
        x, _, mask, _ = batch_tensors(features, groups, torch.zeros(7), 1.)
        out, mean, scale = absolute_relative_features(x, features, mask, [0, 1])
        torch.testing.assert_close(mean, torch.full((45,), .6))
        self.assertEqual(tuple(out.shape), (3, 3, 90))
        self.assertTrue(torch.isfinite(scale).all())
        self.assertEqual(out[0, 2].abs().sum().item(), 0.)
        self.assertEqual(out[2, :2, 45:].max().item(), 8.)
        torch.testing.assert_close(out[0, 0, :45], out[1, 0, :45])
        self.assertFalse(torch.equal(out[0, 0, 45:], out[1, 0, 45:]))


if __name__ == '__main__':
    unittest.main()
