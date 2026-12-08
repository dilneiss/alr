import unittest

import numpy as np

from v9_9_3_relation_sampling import FLIP_SOURCE, sample_class, sampled_sources


class RelationSamplingTests(unittest.TestCase):
    def test_default_matches_legacy_draws(self):
        sources = [FLIP_SOURCE, "natural"] * 10
        actual = sample_class(np.random.default_rng(104), sources, 32)
        expected = np.random.default_rng(104).integers(0, len(sources), 32)
        np.testing.assert_array_equal(actual, expected)

    def test_cap_and_reproducibility(self):
        sources = [FLIP_SOURCE] * 90 + ["natural"] * 10
        rng = np.random.default_rng(104)
        other = np.random.default_rng(104)
        for _ in range(50):
            sample = sample_class(rng, sources, 32, 0.5)
            np.testing.assert_array_equal(sample, sample_class(other, sources, 32, 0.5))
            self.assertEqual(len(sample), 32)
            self.assertLessEqual(sampled_sources(sources, sample)[FLIP_SOURCE], 16)

    def test_fail_closed_without_alternatives(self):
        with self.assertRaises(ValueError):
            sample_class(np.random.default_rng(104), [FLIP_SOURCE], 32, 0.5)

    def test_no_flip_preserves_uniform_sampling(self):
        sources = ["a", "b", "c"]
        np.testing.assert_array_equal(sample_class(np.random.default_rng(104), sources, 32, 0.5),
                                      sample_class(np.random.default_rng(104), sources, 32))


if __name__ == "__main__":
    unittest.main()
