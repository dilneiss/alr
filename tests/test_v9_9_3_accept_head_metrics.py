"""Check the acceptance diagnostics against hand-calculated episode metrics."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_train_accept_head import policy_metrics


class AcceptHeadMetricsTests(unittest.TestCase):
    def test_replay_uses_top1_and_keeps_missing_cases_out_of_resolution_denominator(self):
        rows = [
            {'group': 'present', 'top1_correct': True, 'choice_correct': False},
            {'group': 'present', 'top1_correct': False, 'choice_correct': False},
            {'group': 'present', 'top1_correct': True, 'choice_correct': True},
            {'group': 'absent', 'top1_correct': False, 'choice_correct': False},
            {'group': 'absent', 'top1_correct': False, 'choice_correct': False},
        ]
        result = policy_metrics(rows, [0.9, 0.8, 0.1, 0.8, 0.1], 0.5)
        self.assertEqual(result['correct_resolution'], 1 / 3)
        self.assertEqual(result['selective_accuracy'], 1 / 2)
        self.assertEqual(result['absent_false_accept_rate'], 1 / 2)
        self.assertEqual(result['mixed_selective_accuracy_diagnostic'], 1 / 3)
        historical = policy_metrics(rows, [0.9, 0.8, 0.1, 0.8, 0.1], 0.5, historical=True)
        self.assertEqual(historical['correct_resolution'], 0)

    def test_total_abstention_has_no_selective_accuracy(self):
        rows = [{'group': 'present', 'top1_correct': True, 'choice_correct': False}]
        result = policy_metrics(rows, [0.1], 0.5)
        self.assertEqual(result['correct_resolution'], 0)
        self.assertIsNone(result['selective_accuracy'])

    def test_mismatched_inventory_fails(self):
        with self.assertRaises(ValueError):
            policy_metrics([{'group': 'present'}], [], 0.5)


if __name__ == '__main__':
    unittest.main()
