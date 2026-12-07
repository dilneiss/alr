import json
import struct
import tempfile
import unittest
import zlib
from pathlib import Path

from check_relation_batch_cli import fixture
from v9_9_3_audit_dev_partitions import sha
from v9_9_3_assin2_bundle_transport import COMPACT, HEADER, LEVELS, MAGIC, MAX_RAW, PRIOR, pack, read_bounded, restore, verify_report, write_new


class BundleTransportTests(unittest.TestCase):
    def test_exact_roundtrip_both_widths(self):
        for bits in (8, 16):
            raw = fixture(bits); digest = sha(raw)
            for level in LEVELS:
                self.assertEqual(restore(pack(raw, digest, level), digest), raw)

    def test_rejects_truncation_and_trailing_streams(self):
        raw = fixture(8); digest = sha(raw); packed = pack(raw, digest)
        for size in range(len(packed)):
            with self.assertRaises(ValueError): restore(packed[:size], digest)
        for tail in (b'\x00', zlib.compress(b'other'), packed):
            with self.assertRaises(ValueError): restore(packed+tail, digest)

    def test_rejects_wrong_identity_corruption_and_expansion(self):
        raw = fixture(8); digest = sha(raw); packed = pack(raw, digest)
        for expected in ('0'*64, digest.upper(), ''):
            with self.assertRaises(ValueError): restore(packed, expected)
        for length in (0, MAX_RAW+1, len(raw)-1, len(raw)+1):
            with self.assertRaises(ValueError): restore(MAGIC+struct.pack('<I', length)+packed[12:], digest)
        bomb = packed[:HEADER]+zlib.compress(b'x'*(len(raw)+10000))
        with self.assertRaises(ValueError): restore(bomb, digest)
        corrupted = packed[:-1]+bytes([packed[-1]^1])
        with self.assertRaises(ValueError): restore(corrupted, digest)
        bad = raw[:-1]+bytes([raw[-1]^1])
        with self.assertRaises(ValueError): pack(bad, sha(bad))
        with self.assertRaises(ValueError): restore(MAGIC+struct.pack('<I',len(bad))+bytes.fromhex(sha(bad))+zlib.compress(bad),sha(bad))

    def test_bounded_read_and_no_overwrite(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root)/'test.bin'; write_new(path,b'123')
            self.assertEqual(read_bounded(path,3),b'123')
            with self.assertRaises(ValueError): read_bounded(path,2)
            with self.assertRaises(FileExistsError): write_new(path,b'456')
            self.assertEqual(path.read_bytes(),b'123')

    def test_committed_measurements_and_mutations(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        raw=(audit/'assin2-bundle-transport-v1.json').read_bytes(); pins=[(audit/n).read_bytes() for n in (PRIOR,COMPACT)]
        v=verify_report(raw,*pins)
        self.assertEqual(v['int8']['levels']['9']['encoded_bytes'],211933)
        self.assertEqual(v['int16']['levels']['9']['encoded_bytes'],343949)
        for mutation in ('size','digest','savings','roundtrip','promotion'):
            r=json.loads(raw); variant=r['variants']['int8']; level=variant['levels']['9']
            if mutation=='size':variant['original_bytes']+=1
            elif mutation=='digest':level['restored_sha256']='0'*64
            elif mutation=='savings':level['saved_bytes']+=1
            elif mutation=='roundtrip':level['exact_roundtrip']=False
            else:r['runtime_artifact']=True
            with self.subTest(mutation=mutation),self.assertRaises(ValueError):verify_report(json.dumps(r).encode(),*pins)


if __name__=='__main__':
    unittest.main()
