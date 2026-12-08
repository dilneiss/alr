import unittest

from test_v9_9_3_symbolic_benchmark_capture import fixture
from v9_9_3_symbolic_benchmark_pair import ORDERS, summarize_pairs


def pairs():
    return [{"order": list(order), "runs": {"baseline": fixture(a), "candidate": fixture(b)}}
            for order, a, b in zip(ORDERS, (10, 20, 40, 80), (5, 10, 60, 120))]


class PairedBenchmarkTests(unittest.TestCase):
    def test_paired_medians_and_counts(self):
        result = summarize_pairs(pairs())["direct_true"]["p50_us"]
        self.assertEqual(result, {"baseline_median": 30, "candidate_median": 35,
                                 "paired_candidate_over_baseline_median": 1.0,
                                 "candidate_faster_pairs": 2})

    def test_rejects_wrong_order_and_missing_round(self):
        rows = pairs()
        rows[1]["order"].reverse()
        with self.assertRaises(ValueError):
            summarize_pairs(rows)
        with self.assertRaises(ValueError):
            summarize_pairs(pairs()[:-1])

    def test_rejects_wrong_prediction_or_authorization(self):
        rows = pairs()
        rows[0]["runs"]["candidate"]["cases"][0]["correct"] = 999
        with self.assertRaises(ValueError):
            summarize_pairs(rows)
        rows = pairs()
        rows[0]["runs"]["baseline"]["action_authorized"] = True
        with self.assertRaises(ValueError):
            summarize_pairs(rows)


if __name__ == "__main__":
    unittest.main()
