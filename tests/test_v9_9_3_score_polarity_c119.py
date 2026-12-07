import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_score_polarity_c119 import controls, rank, summarize, winner


class ScorePolarityTests(unittest.TestCase):
    def test_control_inventory(self):
        cases = list(controls())
        self.assertEqual(len(cases), len({c[0] for c in cases}))
        self.assertEqual(len(cases), 48)
        self.assertEqual(sum(c[2] is not None for c in cases), 24)
        for a, b in zip(cases[::2], cases[1::2]):
            self.assertEqual(a[1]["evidence"], b[1]["evidence"])
            self.assertEqual(a[1]["questions"]["q"]["criteria"], list(reversed(b[1]["questions"]["q"]["criteria"])))
            self.assertEqual(a[2], None if b[2] is None else 1-b[2])

    def test_unique_winner(self):
        self.assertIsNone(winner([0.2, 0.2]))
        self.assertEqual(winner([-0.3, -0.1]), 1)

    def test_fixed_rank_and_no_revival(self):
        def features(forward, reverse):
            return [0.0]*7 + forward + reverse + [0.0]*32
        q = dict(action_authorized=False, token_budget=62, baseline_status="resolved", joined=dict(
            tokens=6, abstained=False, level=0, ordinal_pair_features=[
                features([0.1, 0.2, 0.7], [0.1, 0.2, 0.7]),
                features([0.8, 0.1, 0.1], [0.7, 0.2, 0.1])]))
        self.assertEqual(rank(q), dict(baseline=0, directional=1, bidirectional=1, agreement_only=1))
        abstained = copy.deepcopy(q)
        abstained["baseline_status"] = "abstained"
        self.assertTrue(all(v is None for v in rank(abstained).values()))
        q["joined"]["ordinal_pair_features"][0][7] = 0.9
        with self.assertRaisesRegex(ValueError, "invalid relation probabilities"):
            rank(q)

    def test_summary_keeps_negative_acceptance_separate(self):
        methods = ("baseline", "directional", "bidirectional", "agreement_only")
        rows = [dict(id=f"f/{variant}/{i}", gold=i if variant == "positive" else None,
                     predictions={m: i for m in methods}) for variant in ("positive", "negative") for i in (0, 1)]
        result = summarize(rows)["baseline"]
        self.assertEqual(result["correct"], 2)
        self.assertEqual(result["negative_resolved"], 2)
        self.assertEqual(result["order_consistent"], 2)
        with self.assertRaisesRegex(ValueError, "duplicate control"):
            summarize(rows + rows[:1])
