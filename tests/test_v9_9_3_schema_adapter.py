import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_schema_adapter import inventory,expected_provenance,sha


class SchemaAdapterTests(unittest.TestCase):
    def test_inventory_and_provenance(self):
        rows=inventory()
        self.assertEqual(len(rows),222)
        self.assertEqual(len({r['id'] for r in rows}),222)
        self.assertEqual(Counter(r['kind'] for r in rows),{'composition':144,'isolation':78})
        row=next(r for r in rows if r['id']=='locked-free_bytes:all:true:true')
        records,hashes=expected_provenance(row)
        self.assertEqual(records['b_pos']['fields']['/free_bytes'],['disk','free_bytes'])
        self.assertEqual(hashes['b_pos'],sha(row['request']['evidence'][1]['excerpt']))

    def test_excluded_record_has_raw_hash_but_no_converted_trace(self):
        row=next(r for r in inventory() if r['id']=='locked-free_bytes:record_hash:False')
        records,hashes=expected_provenance(row)
        self.assertNotIn('bad',records)
        self.assertIn('bad',hashes)
        self.assertNotEqual(hashes['bad'],row['request']['evidence'][1]['sha256'])


if __name__=='__main__':unittest.main()
