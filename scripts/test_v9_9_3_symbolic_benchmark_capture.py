import json
import unittest

from v9_9_3_symbolic_benchmark_capture import EXPECTED, summarize, validate


def fixture(timing=10):
    return {"synthetic_only": True, "model_free": True, "profile": "fast",
            "debug_assertions": False, "warmup_per_case": 50, "action_authorized": False,
            "cases": [{"case": name, "expected": state, "correct": 1000, "samples": 1000,
                       "p50_us": timing, "p95_us": timing + 1, "p99_us": timing + 2}
                      for name, state in EXPECTED.items()]}


class CaptureTests(unittest.TestCase):
    def test_medians(self):
        result = summarize([json.dumps(fixture(t)) for t in (30, 10, 20)])
        self.assertEqual(len(result), 6)
        self.assertEqual(result["direct_true"], {"p50_us": 20, "p95_us": 21,
                                                "p99_us": 22, "correct": 3000, "samples": 3000})

    def test_rejects_invalid_scope(self):
        for key, value in (("debug_assertions", True), ("model_free", False),
                           ("action_authorized", 0), ("warmup_per_case", 49)):
            report = fixture()
            report[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(json.dumps(report))

    def test_rejects_invalid_case(self):
        for key, value in (("correct", 999), ("samples", True), ("expected", "FALSE"),
                           ("p50_us", 0), ("p95_us", 100), ("p99_us", float("nan")),
                           ("case", "direct_false")):
            report = fixture()
            report["cases"][0][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(json.dumps(report))

    def test_rejects_missing_rounds_and_duplicate_keys(self):
        with self.assertRaises(ValueError):
            summarize([json.dumps(fixture())])
        with self.assertRaises(ValueError):
            validate('{"synthetic_only":true,"synthetic_only":true}')


if __name__ == "__main__":
    unittest.main()
