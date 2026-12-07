import struct
import unittest

from v9_9_3_assin2_lookup_profiles import check_profile_storage


class LookupProfileAuditTests(unittest.TestCase):
    def fixture(self):
        one = struct.pack('<d', 1.0)
        groups = [[(b'aa', one), (b'abc', one)], [(b'xyz', one)]]
        compact = [dict(terms=2, term_bytes=5, offset_bytes=12, idf_index_bytes=4,
                        idf_table_bytes=8, slot_bytes=8, previous_payload_lower_bound=85),
                   dict(terms=1, term_bytes=3, offset_bytes=8, idf_index_bytes=2,
                        idf_table_bytes=8, slot_bytes=4, previous_payload_lower_bound=43)]
        fast = [dict(terms=n, term_bytes=b, offset_bytes=0,idf_index_bytes=0,idf_table_bytes=0,slot_bytes=0,
                     previous_payload_lower_bound=lower,hashmap_payload_lower_bound=lower)
                for n,b,lower in ((2,5,85),(1,3,43))]
        return groups, compact, fast

    def test_profiles_account_for_distinct_representations(self):
        groups, compact, fast = self.fixture()
        self.assertEqual(check_profile_storage([compact],groups,'compact'),check_profile_storage([compact],groups,'short-hash'))
        self.assertEqual(check_profile_storage([fast],groups,'performance'),fast)

    def test_rejects_wrong_profile_and_inaccurate_storage(self):
        groups, compact, fast = self.fixture()
        for profile, records in [('unknown',compact),('performance',compact),('compact',fast)]:
            with self.subTest(profile=profile), self.assertRaises(ValueError):
                check_profile_storage([records],groups,profile)
        fast[0]['hashmap_payload_lower_bound'] -= 1
        with self.assertRaises(ValueError):
            check_profile_storage([fast],groups,'performance')


if __name__=='__main__':
    unittest.main()
