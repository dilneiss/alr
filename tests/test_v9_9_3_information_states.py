import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_eval_information_states import inventory,TRAIN_DOMAINS,TRAIN_FRAMES,HOLD_DOMAINS,HOLD_FRAMES,assess_states,STATES


class InformationStateTests(unittest.TestCase):
    def test_separate_domains_and_constructions(self):
        tr=inventory(TRAIN_DOMAINS,TRAIN_FRAMES);held=inventory(HOLD_DOMAINS,HOLD_FRAMES)
        self.assertEqual((len(tr),len(held)),(168,56))
        self.assertFalse({r['frame'] for r in tr}&{r['frame'] for r in held})
        self.assertFalse({r['context'] for r in tr}&{r['context'] for r in held})
        self.assertEqual({r['state'] for r in held},set(STATES))

    def test_ties_abstain(self):
        row=inventory(HOLD_DOMAINS,HOLD_FRAMES)[:1]
        self.assertEqual(assess_states(row,[dict(scores=[.5]*7,state=None,margin=0.)])['abstained'],1)
        with self.assertRaisesRegex(ValueError,'Invalid state decision'):assess_states(row,[dict(scores=[.5]*7,state='observed',margin=0.)])


if __name__=='__main__':unittest.main()
