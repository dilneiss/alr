import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_semantic_conditions import inventory, compare, atomic_summary


class SemanticConditionTests(unittest.TestCase):
    def test_inventory_has_balanced_language_and_counterfactuals(self):
        rows=inventory()
        self.assertEqual(len(rows),448)
        self.assertEqual(len({r['id'] for r in rows}),448)
        self.assertEqual(Counter(r['language'] for r in rows),{'en':224,'pt':224})
        self.assertEqual(Counter(r['kind'] for r in rows),{'paraphrase_composition':384,'hedge':16,'wrong_subject':16,'expired':16,'policy':16})

    def test_compare_requires_same_expected_inventory(self):
        old=[dict(id='x',expected={'expected_choice':None},all_correct=True)]
        new=[dict(id='x',expected={'expected_choice':None},all_correct=False)]
        self.assertEqual(compare(old,new),{'correct_to_incorrect':1})
        with self.assertRaisesRegex(ValueError,'inventory'):compare(old,[dict(new[0],id='y')])

    def test_atomic_errors_are_not_hidden_by_compound_choice(self):
        row={'expected':{'expected_atoms':{'a':'unknown'}},'outcome':{'atoms':{'a':{'state':'true','semantic_fallback_ids':['obs']}}}}
        result=atomic_summary([row])
        self.assertEqual(result['counts']['correct'],0)
        self.assertEqual(result['incorrect_atoms_using_fallback'],1)
        self.assertEqual(result['transitions']['unknown->true'],1)


if __name__=='__main__':unittest.main()
