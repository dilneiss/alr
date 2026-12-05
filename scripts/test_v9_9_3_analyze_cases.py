"""Consumer-visible fail-closed cases for V9.9.3 oracle diagnostics."""

import unittest

from v9_9_3_analyze_cases import analyze_split


def split():
    return {
        "id_total": 3, "missing_total": 2, "top1_count": 2,
        "accepted_count": 2, "correct_resolution_count": 1,
        "missing_false_accept_count": 1,
        "cases": {"capture_complete": True, "id_total": 3, "missing_total": 2,
                  "id_captured": 3, "missing_captured": 2,
                  "id": [
                      {"gold": "A", "ranking_top_10": [{"label": "A"}, {"label": "B"}],
                       "abstained": False, "prediction": "A", "reason": "accepted"},
                      {"gold": "A", "ranking_top_10": [{"label": "A"}, {"label": "B"}],
                       "abstained": True, "prediction": None, "reason": "low_applicability"},
                      {"gold": "B", "ranking_top_10": [{"label": "A"}, {"label": "B"}],
                       "abstained": False, "prediction": "A", "reason": "accepted"},
                  ],
                  "missing": [{"gold": None, "abstained": False, "prediction": "A"},
                              {"gold": None, "abstained": True, "prediction": None}]}
    }


class CaseAnalysisTests(unittest.TestCase):
    def test_recoverable_rejections_and_far_are_measured_from_every_case(self):
        ceiling, attribution = analyze_split(split())
        self.assertEqual(ceiling["top1"]["numerator"], 2)
        self.assertEqual(ceiling["recall_at_3"]["numerator"], 3)
        self.assertEqual(ceiling["observed_correct_resolution"]["numerator"], 1)
        self.assertEqual(ceiling["observed_missing_far"]["value"], 0.5)
        self.assertEqual(attribution["counts"]["correct_candidate_rejected"], 1)
        self.assertEqual(attribution["counts"]["incorrect_candidate_accepted"], 1)
        self.assertEqual(attribution["correct_top1_rejection_reasons"], {"low_applicability": 1})

    def test_truncation_cannot_masquerade_as_full_population(self):
        data = split()
        data["cases"]["id"].pop()
        with self.assertRaisesRegex(ValueError, "denominators"):
            analyze_split(data)

    def test_invented_aggregate_cannot_replace_raw_measurement(self):
        data = split()
        data["top1_count"] = 3
        with self.assertRaisesRegex(ValueError, "aggregates"):
            analyze_split(data)

    def test_missing_cases_must_include_real_outcomes(self):
        data = split()
        data["cases"]["missing"][0]["prediction"] = None
        with self.assertRaisesRegex(ValueError, "contradictory"):
            analyze_split(data)


if __name__ == "__main__":
    unittest.main()
