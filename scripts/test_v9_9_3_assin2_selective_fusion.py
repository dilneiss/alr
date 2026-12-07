import unittest

from v9_9_3_assin2_selective_fusion import decisions, select, summarize


class SelectiveFusionTests(unittest.TestCase):
    def test_guard_prevents_positive_but_not_negative(self):
        policy = dict(weight=1., guard=.7, positive=.8, negative=.8)
        self.assertEqual(decisions([.6,.8,.9],[.95,.95,.1],policy),[None,1,0])

    def test_selection_uses_calibration_and_respects_support(self):
        y = [1]*40+[0]*40
        s = [.9]*40+[.1]*40
        l = [.95]*40+[.05]*40
        policy, report, count = select(y,s,l)
        self.assertGreater(count,0)
        self.assertEqual(report['correct_accepted'],80)
        self.assertEqual(report['false_affirm'],0)
        self.assertEqual(select(y,s,l),(policy,report,count))
        self.assertEqual(select([1]*29+[0]*29,[.9]*29+[.1]*29,[.9]*29+[.1]*29),(None,None,0))

    def test_false_affirmation_constraint_and_abstention(self):
        y = [1]*40+[0]*40
        p = [.9]*40+[.9]*2+[.1]*38
        self.assertEqual(select(y,p,p),(None,None,0))
        m = summarize([1,0,1,0],[1,1,None,0])
        self.assertEqual(m['false_affirm_rate'],.5)
        self.assertEqual(m['correct_resolution'],.5)
        self.assertIsNone(summarize([0,1],[None,None])['selective_accuracy'])

    def test_bad_calibration_fails(self):
        for y,s,l in [([0,1],[.5],[.5,.5]),([0,1],[.5,float('nan')],[.5,.5]),([1,1],[.5,.5],[.5,.5])]:
            with self.assertRaises(ValueError):
                select(y,s,l)


if __name__=='__main__':
    unittest.main()
