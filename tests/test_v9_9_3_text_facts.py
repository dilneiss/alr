import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_text_facts import inventory,train


class TextFactTests(unittest.TestCase):
    def test_slot_and_syntax_transfer_are_distinct(self):
        rows=inventory();training=train()
        self.assertEqual(len(training),16)
        self.assertEqual(Counter(r['kind'] for r in rows),{'slot_transfer':192,'negative':48,'syntax_transfer':8})
        self.assertEqual(len({r['id'] for r in rows}),len(rows))
        self.assertFalse({e['text'] for e in training}&{e['excerpt'] for r in rows for e in r['request']['evidence']})
        for r in rows:
            if r['kind']=='syntax_transfer':
                self.assertEqual(r['expected_choice'],'apply')
                self.assertIn('novel',r['expected_facts'])
                self.assertEqual(r['expected_excluded'],{})


if __name__=='__main__':unittest.main()
