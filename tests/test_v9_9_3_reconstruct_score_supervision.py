import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_reconstruct_score_supervision import reconstruct,legacy_state
from v9_9_3_reconstruct_kit_choice import is_dev


class ScoreSupervisionTests(unittest.TestCase):
    def fixture(self):
        aid=next(f'fixture-{i}' for i in range(100) if is_dev(f'fixture-{i}'))
        excluded=next(f'other-{i}' for i in range(100) if not is_dev(f'other-{i}'))
        state={'contexto':{'rule':'inspect'},'tarefa':'Review the device'}
        levels=['normal','critical']
        def case(obs,level):
            return {'request':{'state':state,'questions':{'score':{'type':'score','instructions':f'Assess severity.\n\nReport: «{obs}»','criteria':levels},'bool':{'type':'noul','instructions':f'Should repair be scheduled?\n\nReport: «{obs}»'}}},'esperado':{'score':level,'bool':bool(level)}}
        kit={'apps':[{'id':aid,'casos':[case('Normal.',0),case('Broken.',1)]},{'id':excluded,'casos':[case('Excluded.',1)]}]}
        def score(text,y):return {'text':text,'levels':levels,'gold_level':y,'abstain':False}
        def nli(source,label):return {'state':'Premise','proposition':'Hypothesis','gold_relation':label,'language':'pt-BR','source':source}
        bundle={'score_train':[score(legacy_state(state),0),score(legacy_state(state),1),score('Other observation',0)],'noul_train':[nli('assin2_tr','ENTAILMENT'),nli('v96_score_nli_con','CONTRADICTION'),nli('kit_jev_dev_noul','CONTRADICTION')]}
        return kit,bundle

    def test_preserves_question_local_labels_and_separates_boolean_tasks(self):
        kit,bundle=self.fixture();before=copy.deepcopy((kit,bundle));r=reconstruct(kit,bundle)
        self.assertEqual((kit,bundle),before)
        self.assertEqual(r['counts']['legacy_kit_score_rows_removed'],2)
        self.assertEqual(r['counts']['reconstructed_score_rows'],2)
        self.assertEqual(r['counts']['score_conflict_rows'],0)
        self.assertEqual(len(r['score_train']),3)
        self.assertEqual({s['text'] for s in r['score_reconstructed']},{'Report: Normal.','Report: Broken.'})
        self.assertEqual(len(r['boolean_tasks']),2)
        self.assertTrue(all('gold_relation' not in x for x in r['boolean_tasks']))
        self.assertEqual(len(r['factual_nli_train']),1)
        self.assertEqual(r['nli_excluded_sources']['v96_score_nli_con'],1)

    def test_quarantines_conflicts_and_does_not_coerce_boolean_score(self):
        kit,bundle=self.fixture();case=copy.deepcopy(kit['apps'][0]['casos'][0]);case['esperado']['score']=1;kit['apps'][0]['casos'].append(case)
        invalid=copy.deepcopy(case);invalid['esperado']['score']=True;kit['apps'][0]['casos'].append(invalid)
        r=reconstruct(kit,bundle)
        self.assertEqual(r['counts']['score_conflict_rows'],2)
        self.assertEqual(r['counts']['score_unsupported_gold'],1)
        self.assertEqual(len(r['score_train']),2)


if __name__=='__main__':unittest.main()
