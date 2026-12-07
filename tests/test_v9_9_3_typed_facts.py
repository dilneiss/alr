import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_typed_facts import inventory, assess_typed


class TypedFactTests(unittest.TestCase):
    def test_controlled_inventory_and_integer_precision(self):
        rows=inventory()
        self.assertEqual(len(rows),282)
        self.assertEqual(len({r['id'] for r in rows}),282)
        self.assertEqual(Counter(r['kind'] for r in rows),{'composition':192,'isolation':90})
        row=next(r for r in rows if r['id']=='archive:all:true:true')
        self.assertEqual(row['claims'][1]['value']['value'],9007199254740993)

    def test_wrong_evidence_attribution_fails_even_when_state_matches(self):
        row=next(r for r in inventory() if r['id']=='assembly:all:true:true')
        out=dict(research_only=True,formal_qualification=False,action_authorized=False,eligible_ids=['a_pos','b_pos'],excluded={},atoms={'a':{'state':'true','support_ids':['b_pos'],'contradiction_ids':[]},'b':{'state':'true','support_ids':['b_pos'],'contradiction_ids':[]}},states=row['expected_states'],diagnostic_choice='apply')
        result=assess_typed(row,out)
        self.assertTrue(result['checks']['states'])
        self.assertFalse(result['checks']['exact_trace'])
        self.assertFalse(result['all_correct'])


if __name__=='__main__':unittest.main()
