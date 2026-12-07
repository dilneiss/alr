import struct
import unittest

from v9_9_3_assin2_packed_vocabulary import check_storage


class PackedVocabularyAuditTests(unittest.TestCase):
    def fixture(self):
        one = struct.pack('<d', 1.0)
        groups = [[(b'aa', one), (b'abc', one)], [(b'xyz', one)]]
        records = [dict(terms=2, term_bytes=5, offset_bytes=12, idf_index_bytes=4,
                        idf_table_bytes=8, slot_bytes=8, previous_payload_lower_bound=85),
                   dict(terms=1, term_bytes=3, offset_bytes=8, idf_index_bytes=2,
                        idf_table_bytes=8, slot_bytes=4, previous_payload_lower_bound=43)]
        return records, groups

    def test_reconciles_array_sizes(self):
        records, groups = self.fixture()
        result = check_storage([records], groups)
        self.assertEqual([r['packed_payload_bytes'] for r in result], [37,25])

    def test_rejects_tampering(self):
        for key in ('term_bytes','offset_bytes','idf_index_bytes','idf_table_bytes','slot_bytes','previous_payload_lower_bound'):
            records, groups = self.fixture()
            records[0][key] += 1
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_storage([records], groups)
        records, groups = self.fixture()
        with self.assertRaises(ValueError):
            check_storage([records[:1]], groups)


if __name__ == '__main__':
    unittest.main()
