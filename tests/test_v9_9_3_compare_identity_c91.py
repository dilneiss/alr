import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_compare_identity_c91 import compare_outputs, summarize


class EncoderIdentityComparisonTests(unittest.TestCase):
    def test_exact_parity(self):
        reference = dict(content_identity="a", encoder_identity="b", output_digests=["c"])
        compare_outputs(reference, dict(reference))
        for key in reference:
            changed = dict(reference)
            changed[key] = "changed"
            with self.subTest(key=key), self.assertRaises(ValueError):
                compare_outputs(reference, changed)

    def test_paired_median(self):
        baseline = [{"encoder_warm_ns_per_call": n} for n in (4000, 5000, 4500)]
        candidate = [{"encoder_warm_ns_per_call": n} for n in (200, 300, 250)]
        result = summarize(baseline, candidate)
        self.assertEqual(result["speedup"], 18)
        self.assertAlmostEqual(result["reduction_fraction"], 17 / 18)
        with self.assertRaises(ValueError):
            summarize(baseline[:2], candidate)
        with self.assertRaises(ValueError):
            summarize(baseline, [{"encoder_warm_ns_per_call": 0}] * 3)


if __name__ == "__main__":
    unittest.main()
