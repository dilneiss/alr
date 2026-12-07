import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_diagnose_evidence_ceiling import aggregate,choice,diagnose_case


class EvidenceCeilingTests(unittest.TestCase):
    def test_oracle_cannot_hide_masked_conflict(self):
        a=dict(op='atom',proposition='a');b=dict(op='atom',proposition='b')
        alternatives={'first':dict(op='any',terms=[a,b]),'second':dict(op='not',term=a)}
        self.assertIsNone(choice({'a':'true','b':'conflicting'},alternatives))
        self.assertEqual(choice({'a':'true','b':'unknown'},alternatives),'first')
        self.assertEqual(aggregate({'a':['true','false'],'b':[]}),{'a':'conflicting','b':'unknown'})

    def test_oracles_separate_missed_retrieval_from_wrong_polarity(self):
        a=dict(op='atom',proposition='a');b=dict(op='atom',proposition='b')
        row=dict(id='case',partition='report',family='fixture',expected_choice=None,expected_atoms={'a':'conflicting','b':'false'},contrasts=[dict(proposition='a'),dict(proposition='b')],request=dict(evidence=[dict(id=x) for x in ('a_yes','a_no','b_no')],alternatives={'first':a,'second':b}))
        vote=lambda ident,state:dict(evidence_id=ident,state=state)
        captured=dict(outcome=dict(outcome=dict(eligible_ids=['a_yes','a_no','b_no'],excluded={},atoms={'a':dict(state='true'),'b':dict(state='false')}),votes={'a':[vote('a_yes','true'),vote('a_no','unknown'),vote('b_no','unknown')],'b':[vote('a_yes','unknown'),vote('a_no','unknown'),vote('b_no','false')]}))
        records=[dict(evidence_id='a_yes',assigned_premise='a',state='assigned'),dict(evidence_id='a_no',assigned_premise='a',state='unresolved'),dict(evidence_id='b_no',assigned_premise='b',state='assigned')]
        d=diagnose_case(row,captured,records)
        self.assertEqual(d['choices']['recorded_votes'],'first')
        self.assertEqual(d['choices']['oracle_relevance'],'first')
        self.assertIsNone(d['choices']['oracle_polarity_on_retrieved'])
        self.assertTrue(d['conflicts'][0]['all_retrieved']);self.assertFalse(d['conflicts'][0]['all_polarities_correct'])
        records[1]['assigned_premise']=None
        self.assertEqual(diagnose_case(row,captured,records)['choices']['oracle_polarity_on_retrieved'],'first')
        with self.assertRaises(ValueError):diagnose_case(row,captured,records[:-1])


if __name__=='__main__':unittest.main()
