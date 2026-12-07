import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_profile_encoder_c77 import compare, summarize


def sample(digest='a'*64, us=100):
    return dict(output_sha256=digest,cache={'hits':4,'misses':2,'entries':2},dequant_matrix_bytes=0,uncached_encode_pair={'p50_us':us,'p95_us':2*us},peak_working_set_bytes=1000)


class EncoderProfileTests(unittest.TestCase):
    def test_exact_output_parity_required_across_all_runs(self):
        self.assertEqual(compare([sample(),sample()],[sample(us=80),sample(us=80)])['speedup'],1.25)
        with self.assertRaises(ValueError):compare([sample(),sample()],[sample(us=80),sample(digest='b'*64)])

    def test_cache_inventory_change_is_rejected(self):
        changed=sample();changed['cache']={'hits':5,'misses':1,'entries':1}
        with self.assertRaises(ValueError):compare([sample()],[changed])

    def test_profile_inventory_mismatch_is_rejected(self):
        with self.assertRaises(ValueError):summarize({'rows':[{'id':'x'}],'encoder_profile':{'encode_calls':0}}, {})
