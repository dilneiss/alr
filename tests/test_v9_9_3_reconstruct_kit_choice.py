import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_reconstruct_kit_choice import reconstruct,is_dev,split_for


class ReconstructKitChoiceTests(unittest.TestCase):
    def fixture(self):
        dev=next(f'dev-{i}' for i in range(100) if is_dev(f'dev-{i}'))
        excluded=next(f'held-{i}' for i in range(100) if not is_dev(f'held-{i}'))
        criteria={'a':'keep the unit','b':'repair the unit'}
        def case(fact,answer):
            return {'request':{'state':{'task':'Inspect the unit'},'questions':{'q':{'type':'choice','criteria':criteria.copy(),'instructions':f'Choose a procedure.\n\nInspection: «{fact}»'}}},'esperado':{'q':answer}}
        return {'apps':[{'id':dev,'casos':[case('Unit is operational.','a'),case('Unit is damaged.','b')]},{'id':excluded,'casos':[case('Excluded observation.','b')]}]}

    def test_distinct_observations_recover_collapsed_labels_without_touching_gold(self):
        fixture=self.fixture(); before=copy.deepcopy(fixture); report=reconstruct(fixture)
        rows=report['train']+report['holdout']
        self.assertEqual(before,fixture)
        self.assertEqual(len(rows),2)
        self.assertEqual(report['counts']['collapsed_state_conflict_groups'],1)
        self.assertEqual(report['counts']['collapsed_state_conflict_rows'],2)
        self.assertEqual(report['counts']['excluded_nondev_apps'],1)
        self.assertEqual({r['gold'] for r in rows},{'a','b'})
        self.assertEqual({r['request']['evidence'][0]['excerpt'] for r in rows},{'Inspection: Unit is operational.','Inspection: Unit is damaged.'})
        self.assertTrue(all(r['split']==split_for(r['family']) for r in rows))
        self.assertTrue(all(e['trust_tier']=='unverified' for r in rows for e in r['request']['evidence']))

    def test_conflicting_reconstruction_quarantined_and_no_inferred_payload(self):
        fixture=self.fixture(); cases=fixture['apps'][0]['casos']
        duplicate=copy.deepcopy(cases[0]);duplicate['esperado']['q']='b';cases.append(duplicate)
        missing=copy.deepcopy(cases[1]);missing['request']['questions']['q']['instructions']='No explicit observation.';cases.append(missing)
        report=reconstruct(fixture)
        self.assertEqual(report['counts']['quarantined_conflicting_rows'],2)
        self.assertEqual(report['counts']['no_explicit_question_payload'],1)
        self.assertEqual(len(report['train']+report['holdout']),1)


if __name__=='__main__':unittest.main()
