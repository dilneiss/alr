import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_scoped_conditions import inventory, assess


class ScopedConditionTests(unittest.TestCase):
    def test_exhaustive_controlled_inventory(self):
        rows=inventory()
        self.assertEqual(len(rows),276)
        self.assertEqual(len({r['id'] for r in rows}),276)
        self.assertEqual(Counter(r['kind'] for r in rows),{'composition':192,'scope':80,'rival':4})

    def test_trace_may_not_use_excluded_record(self):
        case=next(r for r in inventory() if r['kind']=='scope')
        out=dict(research_only=True,formal_qualification=False,action_authorized=False,eligible_ids=['a_pos'],excluded=case['expected_excluded'],atoms={'a':{'state':'true','support_ids':['excluded'],'contradiction_ids':[]}},states=case['expected_states'],diagnostic_choice=None)
        with self.assertRaisesRegex(ValueError,'Excluded evidence'):assess(case,out)


if __name__=='__main__':unittest.main()
