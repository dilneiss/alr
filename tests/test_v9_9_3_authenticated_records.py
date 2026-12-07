import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_authenticated_records import inventory_sessions,tag


class AuthenticatedRecordsTests(unittest.TestCase):
    def test_independent_hmac_framing_and_mutations(self):
        row=inventory_sessions()[0]['steps'][0]['step']['input']['envelopes'][0]
        self.assertEqual(tag(row),row['mac_hex'])
        self.assertNotEqual(tag(dict(row,nonce='other')),row['mac_hex'])
        self.assertNotEqual(tag(dict(row,evidence_json=row['evidence_json']+' ')),row['mac_hex'])

    def test_session_inventory_preserves_atomic_retry(self):
        sessions=inventory_sessions()
        self.assertEqual(len(sessions[0]['steps']),144)
        self.assertEqual(len({s['name'] for s in sessions}),len(sessions))
        for s in sessions:
            if len(s['steps'])==2 and s['steps'][0]['error']:
                self.assertIsNone(s['steps'][1]['error'])


if __name__=='__main__':unittest.main()
