import hashlib
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_translation_binary_c151 import pack, unpack
from v9_9_3_translation_c150 import Translation

class TranslationBinaryTests(unittest.TestCase):
    def setUp(self):
        self.artifact=Translation().fit([("refund","money back"),("login","enter account")]).artifact()

    def test_lossless_and_deterministic(self):
        binary=pack(self.artifact)
        self.assertEqual(unpack(binary),self.artifact)
        self.assertEqual(pack(unpack(binary)),binary)

    def test_checksum_detects_corruption(self):
        binary=bytearray(pack(self.artifact))
        binary[25]^=1
        with self.assertRaisesRegex(ValueError,"checksum"):
            unpack(bytes(binary))

    def test_truncated_and_rehashed_trailing_rejected(self):
        binary=pack(self.artifact)
        for body in (binary[:-33],binary[:-32]+b"extra"):
            with self.assertRaises(ValueError):
                unpack(body+hashlib.sha256(body).digest())

    def test_invalid_probabilities(self):
        for bad in (float("nan"),-1.,0.,float("inf")):
            artifact=Translation().fit([("refund","money back")]).artifact()
            artifact["background"]["money"]=bad
            with self.assertRaises(ValueError):pack(artifact)

    def test_invalid_edge_rejected(self):
        self.artifact["table"]["refund"]["unknown"]=.1
        with self.assertRaises(ValueError):pack(self.artifact)

if __name__=="__main__":
    unittest.main()
