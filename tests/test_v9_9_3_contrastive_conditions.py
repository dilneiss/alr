import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_contrastive_conditions import CONTROL_FAMILIES, FRESH_FAMILIES, inventory, summarize


class ContrastiveConditionsTests(unittest.TestCase):
    def test_disjoint_family_inventory_and_scope(self):
        control=inventory(CONTROL_FAMILIES,'control');fresh=inventory(FRESH_FAMILIES,'fresh')
        self.assertEqual(len(control),256);self.assertEqual(len(fresh),420)
        self.assertFalse({r['family'] for r in control}&{r['family'] for r in fresh})
        self.assertEqual(len({r['id'] for r in control+fresh}),676)
        for r in fresh:
            self.assertEqual({c['proposition'] for c in r['contrasts']},set(r['expected_atoms']))
            self.assertTrue(all(c['proposition']!=c['opposite'] for c in r['contrasts']))
            if r['kind'] not in ('exact','paraphrase'):self.assertIsNone(r['expected_choice'])

    def test_summary_does_not_count_wrong_abstentions_as_correct(self):
        rows=[dict(expected_choice='first',choice_correct=False,wrong_choice=False,correct_resolution=False,atoms=[dict(expected='conflicting',actual='unknown')]),dict(expected_choice=None,choice_correct=False,wrong_choice=True,correct_resolution=False,atoms=[dict(expected='unknown',actual='true')])]
        m=summarize(rows)
        self.assertEqual(m['correct_choice'],0);self.assertEqual(m['expected_resolved'],1)
        self.assertEqual(m['wrong_choice'],1);self.assertEqual(m['unknown_atoms_incorrectly_settled'],1);self.assertEqual(m['conflicting_atoms_missed'],1)


if __name__=='__main__':unittest.main()
