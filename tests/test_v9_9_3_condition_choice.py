import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_condition_choice import check_conditions


class ConditionChoiceTests(unittest.TestCase):
    def test_policy_cannot_provide_factual_relation(self):
        row={'documents':[{'evidence_id':'policy','source_type':'policy_document','truncated':False}], 'condition_rows':[{'label':'a','relations':[],'max_support':0.,'max_contradiction':0.},{'label':'b','relations':[],'max_support':0.,'max_contradiction':0.}], 'condition_ranking':[]}
        self.assertEqual(check_conditions(row,['a','b']),(None,None))
        row['condition_rows'][0]['relations']=[{'evidence_id':'policy','relation':[1.,0.,0.],'structural_state':'affirmative'}]
        with self.assertRaisesRegex(ValueError,'Ineligible'):check_conditions(row,['a','b'])

    def test_relation_ranking_does_not_hide_contradiction(self):
        row={'documents':[{'evidence_id':k,'source_type':'document','truncated':False} for k in ('x','y')], 'condition_rows':[{'label':'a','relations':[{'evidence_id':'x','relation':[.9,.1,0.],'structural_state':'affirmative'},{'evidence_id':'y','relation':[0.,.1,.9],'structural_state':'negative'}],'max_support':.9,'max_contradiction':.9},{'label':'b','relations':[{'evidence_id':'x','relation':[.6,.3,.1],'structural_state':'affirmative'}],'max_support':.6,'max_contradiction':.1}], 'condition_ranking':[['b',.5],['a',0.]]}
        self.assertEqual(check_conditions(row,['a','b']),('b','b'))


if __name__=='__main__':unittest.main()
