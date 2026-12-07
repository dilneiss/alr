import unittest

from v9_9_3_assin2_fresh_baselines import choose_threshold, metrics, outcome, structural, labels


class FreshBaselineTests(unittest.TestCase):
    def test_calibration_requires_support_and_precision(self):
        self.assertIsNone(choose_threshold([1]*29,[.99]*29,True)["threshold"])
        self.assertIsNone(choose_threshold([0,1]*40,[.99]*80,True)["threshold"])
        result = choose_threshold([1]*30+[0]*10,[.8]*30+[.51]*10,True)
        self.assertGreater(result["threshold"],.51)
        self.assertEqual(result["accepted"],30)

    def test_abstention_and_false_affirmations(self):
        result = metrics([1,0,1,0],[.95,.92,.4,.01],.9,.9)
        self.assertEqual(result["accepted"],3)
        self.assertEqual(result["correct_accepted"],2)
        self.assertEqual(result["false_affirm_rate"],.5)
        self.assertEqual(result["correct_resolution"],.5)
        self.assertIsNone(outcome(.5,None,.5))
        self.assertIsNone(metrics([0,1],[.1,.9],None,None)["selective_accuracy"])

    def test_invalid_probabilities_fail_closed(self):
        for p in (float("nan"),float("inf"),-1,1.1):
            with self.assertRaises(ValueError):
                metrics([1],[p],.9,.9)

    def test_directional_features_and_binary_gold(self):
        a = dict(premise="A B C",hypothesis="A B")
        b = dict(premise="A B",hypothesis="A B C")
        self.assertNotEqual(structural(a),structural(b))
        self.assertEqual(labels([{"entailment":"none"},{"entailment":"entailment"}]),[0,1])
        with self.assertRaises(KeyError):
            labels([{"entailment":"contradiction"}])


if __name__ == "__main__":
    unittest.main()
