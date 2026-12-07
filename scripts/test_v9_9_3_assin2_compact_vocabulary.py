import struct
import unittest

from v9_9_3_assin2_compact_vocabulary import encode_compact, read_vocab, unpack_bundle
from v9_9_3_assin2_rust_bundle import pack


class CompactVocabularyTests(unittest.TestCase):
    def fixture(self):
        one,two=struct.pack('<d',1.0),struct.pack('<d',2.5)
        return [[(s.encode('utf8'),idf) for s,idf in [('aa',one),('aa bb',two),('á',one),('â',two)]],
                [(b' aa',one),(b' aab',one)]]

    def test_exact_roundtrip_with_partial_utf8_prefix(self):
        groups=self.fixture();data=encode_compact(groups)
        self.assertEqual(read_vocab(data,True),groups)
        self.assertEqual(encode_compact(read_vocab(data,True)),data)

    def test_malformed_compact_data(self):
        data=encode_compact(self.fixture())
        for n in range(len(data)):
            with self.assertRaises(ValueError):read_vocab(data[:n],True)
        with self.assertRaises(ValueError):read_vocab(data+b'\x00',True)
        bad=bytearray(data);bad[30:32]=struct.pack('<H',1)
        with self.assertRaises(ValueError):read_vocab(bytes(bad),True)

    def test_bundle_hashes_and_bounds(self):
        parts=[b'head',b'head2',encode_compact(self.fixture()),b'config']
        data=pack(parts)
        self.assertEqual(unpack_bundle(data),parts)
        with self.assertRaises(ValueError):unpack_bundle(data+b'\x00')
        bad=bytearray(data);bad[152]^=1
        with self.assertRaises(ValueError):unpack_bundle(bytes(bad))


if __name__=='__main__':
    unittest.main()
