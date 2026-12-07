import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_bench_identity_c90 import BASE, METRICS, validate


def fixture():
    row = dict.fromkeys(METRICS, 100.0)
    row.update(cache_hits=10000, cache_misses=4, cache_entries=4,
               cold_cache_ns=[100, 200, 300, 400],
               content_identity="a" * 64, encoder_identity="b" * 64,
               output_digests=["c" * 64] * 4)
    return dict(source_snapshot="d" * 64, base_sha256=BASE, mode="f32",
                development_only=True, formal_qualification=False,
                promotion_eligible=False, rows=[copy.deepcopy(row) for _ in range(3)])


class EncoderIdentityBenchTests(unittest.TestCase):
    def test_median(self):
        report = fixture()
        report["rows"][2]["identity_cold_ns"] = 300
        summary = validate(report, "d" * 64, "f32")
        self.assertEqual(summary["identity_cold_ns"], 100)
        self.assertEqual(summary["cold_cache_median_ns"], 250)

    def test_rejects_scope_and_binding(self):
        for key, value in (("mode", "int8"), ("source_snapshot", "e" * 64),
                           ("base_sha256", "e" * 64), ("promotion_eligible", True)):
            report = fixture()
            report[key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(report, "d" * 64, "f32")

    def test_rejects_corruption(self):
        for key, value in (("cache_hits", 9999), ("identity_cold_ns", float("nan")),
                           ("cold_cache_ns", [-1, 1, 1, 1]),
                           ("encoder_identity", "e" * 64), ("output_digests", ["c" * 64] * 3)):
            report = fixture()
            report["rows"][2][key] = value
            with self.subTest(key=key), self.assertRaises(ValueError):
                validate(report, "d" * 64, "f32")


if __name__ == "__main__":
    unittest.main()
