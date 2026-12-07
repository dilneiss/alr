import hashlib
import struct
import unittest

from v9_9_3_assin2_rust_bundle import pack, prediction_error, validate_benchmark


class RelationBundleAuditTests(unittest.TestCase):
    def test_canonical_envelope(self):
        parts = [b'a', b'bc', b'def', b'ghij']
        encoded = pack(parts)
        self.assertEqual(encoded[:8], b'ALRREL01')
        self.assertEqual(encoded[152:], b''.join(parts))
        for i, part in enumerate(parts):
            start = 8 + 36*i
            self.assertEqual(struct.unpack_from('<I', encoded, start)[0], len(part))
            self.assertEqual(encoded[start+4:start+36], hashlib.sha256(part).digest())

    def test_section_bounds(self):
        for parts in ([b'a']*3, [b'a']*5, [b'', b'b', b'c', b'd'], [b'a'*1025,b'b',b'c',b'd']):
            with self.assertRaises(ValueError):
                pack(parts)

    def test_prediction_comparison_fails_closed(self):
        valid = dict(structural_probability=.25, lexical_probability=.75, decision=None)
        self.assertEqual(prediction_error([valid],[valid],1),0)
        for modified in (dict(valid,lexical_probability=float('nan')),dict(valid,lexical_probability=float('inf')),
                         dict(valid,lexical_probability=2),dict(valid,decision=True),dict(valid,decision=1),
                         dict(valid,lexical_probability=.751)):
            with self.assertRaises(ValueError):
                prediction_error([valid],[modified],1)
        with self.assertRaises(ValueError):
            prediction_error([valid],[],1)

    def test_benchmark_reconciles_counts_quantiles_and_rate(self):
        valid = dict(rows=2,iterations=20,load_ns=100,elapsed_ns=2000,p50_ns=50,p95_ns=80,p99_ns=100,throughput_per_second=10_000_000.)
        self.assertEqual(validate_benchmark([valid],2),valid)
        for altered in (dict(valid,rows=1),dict(valid,iterations=19),dict(valid,p99_ns=40),dict(valid,elapsed_ns=0),dict(valid,throughput_per_second=1.),dict(valid,throughput_per_second=float('nan'))):
            with self.assertRaises(ValueError):
                validate_benchmark([altered],2)


if __name__=='__main__':
    unittest.main()
