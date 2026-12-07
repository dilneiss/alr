import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_semantic_text_facts import fresh_inventory, train, prior_inventory


class SemanticTextFactTests(unittest.TestCase):
    def test_fresh_cases_have_distinct_text_and_balanced_value_controls(self):
        rows=fresh_inventory()
        self.assertEqual(len(rows),64)
        self.assertEqual(len({r['id'] for r in rows}),64)
        self.assertEqual(Counter(r['kind'] for r in rows),{'fresh_positive':24,'fresh_negative':40})
        self.assertEqual(Counter(r['language'] for r in rows),{'en':32,'pt':32})
        self.assertEqual(sum(r['expected_choice']=='reject' for r in rows),8)
        self.assertFalse({e['text'] for e in train()}&{e['excerpt'] for r in rows for e in r['request']['evidence']})
        self.assertFalse({r['id'] for r in rows}&{r['id'] for r in prior_inventory()})


if __name__=='__main__':unittest.main()
