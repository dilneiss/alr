import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_eval_choice_document_windows import top_label, validate_rankings


class ChoiceDocumentWindowsTests(unittest.TestCase):
    def test_ties_are_not_counted_as_correct_rankings(self):
        self.assertIsNone(top_label([]))
        self.assertIsNone(top_label([['a', 1.0], ['b', 1.0]]))
        self.assertIsNone(top_label([['a', 1.0], ['b', 0.99999]]))
        self.assertEqual(top_label([['a', 1.0], ['b', 0.8]]), 'a')

    def test_rejects_missing_labels_and_authorized_actions(self):
        ranking = [{'label':'a','raw_logit':1.0},{'label':'b','raw_logit':0.0}]
        row = {'joined':{'ranking':ranking},'documents':[{'outcome':{'ranking':ranking}}], 'mean_centered_ranking':[['a',0.5],['b',-0.5]], 'action_authorized':False}
        validate_rankings(row, ['a','b'])
        for field, value in [('mean_centered_ranking',[['a',0.5]]),('action_authorized',True)]:
            bad=copy.deepcopy(row); bad[field]=value
            with self.assertRaises(ValueError):
                validate_rankings(bad,['a','b'])
        bad=copy.deepcopy(row); bad['joined']['ranking'][0]['raw_logit']=float('nan')
        with self.assertRaises(ValueError):
            validate_rankings(bad,['a','b'])


if __name__=='__main__': unittest.main()
