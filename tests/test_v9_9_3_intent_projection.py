import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_train_intent_projection import POOLS,split_pools


class IntentProjectionTests(unittest.TestCase):
    def test_whole_classes_are_disjoint(self):
        bundle={'choice_pools':{p:{'candidates':[dict(label=f'l{i}',primary=f'{p} primary {i}',paraphrase=f'{p} alternate {i}') for i in range(10)],'queries':[dict(label=f'l{i}',text=f'{p} utterance {i}') for i in range(10)]} for p in POOLS}}
        result=split_pools(bundle)
        for name in POOLS:
            tr=result[name+':train'];held=result[name+':holdout']
            self.assertEqual(len(tr['candidates']),8)
            self.assertEqual(len(held['candidates']),2)
            self.assertFalse({r['label'] for r in tr['queries']} & {r['label'] for r in held['queries']})


if __name__=='__main__':unittest.main()
