import json
import unittest
from pathlib import Path

from v9_9_3_assin2_grouped_soft_alignment import EXTRA, fit_idf, grams, reconcile, similarity, soft_features, verify_report


class GroupedSoftAlignmentTests(unittest.TestCase):
    def test_approximate_matching_never_fuzzes_numbers_or_negation(self):
        self.assertGreater(similarity('casa','casas',grams('casa'),grams('casas')),0.)
        self.assertEqual(similarity('1234','1235',grams('1234'),grams('1235')),0.)
        self.assertEqual(similarity('nunca','nuncas',grams('nunca'),grams('nuncas')),0.)
        self.assertEqual(similarity('1234','1234',grams('1234'),grams('1234')),1.)
        row=dict(premise='nunca pagou 120',hypothesis='pagou 121')
        features=soft_features(row,{})
        self.assertEqual(len(features),len(EXTRA))
        self.assertEqual(features[7:9],[1,1])
        self.assertEqual(features[16:18],[0,1])
        swapped=soft_features(dict(premise=row['hypothesis'],hypothesis=row['premise']),{})
        self.assertEqual(swapped,features[9:]+features[:9])

    def test_idf_fits_unique_train_texts_only(self):
        rows=[dict(premise='aa bb',hypothesis='aa cc'),dict(premise='aa bb',hypothesis='aa cc')]
        weights=fit_idf(rows)
        self.assertEqual(weights['aa'],1.)
        self.assertGreater(weights['bb'],1.)
        self.assertEqual(weights['bb'],weights['cc'])
        self.assertNotIn('unseen',weights)

    def test_family_split_is_rejected(self):
        observations=[dict(row=i,family=i,fold=i//2,label=i%2,base=.5,soft_alignment=.6) for i in range(10)]
        self.assertEqual(reconcile(observations)['overall']['families'],10)
        observations[2]['family']=0
        with self.assertRaises(ValueError):reconcile(observations)

    def test_committed_fold_evidence(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        raw=(audit/'assin2-grouped-soft-alignment-v1.json').read_bytes();prior=(audit/'assin2-relation-interactions-v1.json').read_bytes()
        result=verify_report(raw,prior)['overall']
        self.assertEqual(result['base']['correct'],4228)
        self.assertEqual(result['soft_alignment']['correct'],4220)
        self.assertEqual((result['rescued'],result['regressed']),(117,125))
        self.assertEqual(result['families'],819)
        for change in ('summary','fold','promotion','protocol'):
            report=json.loads(raw)
            if change=='summary':report['summary']['overall']['base']['correct']+=1
            elif change=='fold':report['observations'][0]['fold']=(report['observations'][0]['fold']+1)%5
            elif change=='promotion':report['formal_qualification']=True
            else:report['protocol']['parameters']['max_iter']+=1
            with self.subTest(change=change),self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),prior)


if __name__=='__main__':
    unittest.main()
