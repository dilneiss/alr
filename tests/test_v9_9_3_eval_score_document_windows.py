import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_score_document_windows import distribution,modal,pool


class ScoreWindowTests(unittest.TestCase):
    def test_preserves_abstention_and_ties(self):
        self.assertIsNone(distribution({'abstained':True},[0,1]))
        self.assertIsNone(pool([None]))
        self.assertIsNone(modal([.5,.5]))
        self.assertEqual(pool([None,[.2,.8],[.8,.2]]),[.5,.5])
        self.assertEqual(modal([.1,.9]),1)

    def test_checks_distribution_and_expectation(self):
        self.assertEqual(distribution({'abstained':False,'probabilities':[.2,.8],'score':.8},[0,1]),[.2,.8])
        with self.assertRaisesRegex(ValueError,'expectation'):distribution({'abstained':False,'probabilities':[.2,.8],'score':1},[0,1])
        with self.assertRaisesRegex(ValueError,'distribution'):distribution({'abstained':False,'probabilities':[.2,.9],'score':.9},[0,1])
        with self.assertRaisesRegex(ValueError,'level count'):pool([[.2,.8],[1.]])


if __name__=='__main__':unittest.main()
