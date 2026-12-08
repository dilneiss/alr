import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_retention_data import retention_indices,paired_retention,correct_teacher_positions,retention_groups,sample_grouped_retention,hard_example_weights
import numpy as np
from v9_9_3_relation_training_data import fingerprint


def row(a,b,label,kind='old'):
    return dict(state=a,proposition=b,label=label,kind=kind)


def corpus(train,held):
    return dict(train=train,holdout=held,train_sha256=fingerprint(train),holdout_sha256=fingerprint(held),development_only=True,formal_qualification=False)


class RetentionTests(unittest.TestCase):
    def test_hard_example_weights_are_bounded_and_aligned(self):
        self.assertEqual(hard_example_weights([0, 1, 1], [0, 2, 1], 4), [1.0, 4.0, 1.0])
        self.assertEqual(hard_example_weights([0], [2], 1), [1.0])
        for weight in (0, 17, float('nan'), float('inf')):
            with self.assertRaises(ValueError):
                hard_example_weights([0], [1], weight)
        for predictions, labels in (([], []), ([0], [0, 1]), ([3], [1])):
            with self.assertRaises(ValueError):
                hard_example_weights(predictions, labels, 4)

    def test_grouped_retention_is_balanced_and_reproducible(self):
        rows = [dict(kind='common' if i < 12 else 'rare', language='en', label=0) for i in range(16)]
        groups = retention_groups(rows, list(range(16)))
        draw = sample_grouped_retention(groups, 8, np.random.default_rng(7))
        self.assertEqual(draw, sample_grouped_retention(groups, 8, np.random.default_rng(7)))
        self.assertEqual(len(set(draw)), 8)
        self.assertEqual(sum(i >= 12 for i in draw), 4)
        draw = sample_grouped_retention(groups, 16, np.random.default_rng(7))
        self.assertEqual(set(draw), set(range(16)))
        with self.assertRaises(ValueError):
            sample_grouped_retention(groups, 17, np.random.default_rng(7))
        with self.assertRaises(ValueError):
            retention_groups(rows, [0, 0])

    def test_selective_teacher_retains_only_correct_training_predictions(self):
        self.assertEqual(correct_teacher_positions([2,0,1],[2,1,1],[0,1,2]),[0,2])
        with self.assertRaisesRegex(ValueError,'No correct'):correct_teacher_positions([0],[1],[0])
        with self.assertRaisesRegex(ValueError,'out of range'):correct_teacher_positions([2],[1],[0])
        with self.assertRaisesRegex(ValueError,'inventory'):correct_teacher_positions([0,0],[1,1],[0])

    def test_replay_requires_identical_prior_rows_and_excludes_both_holdouts(self):
        old=row('Bird flies','Animal flies',0); new=row('Door opens','Door closes',2)
        prior=corpus([old],[row('Holdout sentence','Another sentence',1)])
        current=corpus([new,old],[row('Reserved sentence','Other premise',1)])
        self.assertEqual(retention_indices(prior,current),[1])
        with self.assertRaisesRegex(ValueError,'missing or changed'):
            retention_indices(prior,corpus([dict(old,label=1)],[]))
        with self.assertRaisesRegex(ValueError,'Holdout text'):
            retention_indices(prior,corpus([old],[row('BIRD FLIES.','New sentence',1)]))
        with self.assertRaisesRegex(ValueError,'Holdout text'):
            retention_indices(corpus([old],[row('Animal flies','Old holdout',1)]),current)

    def test_paired_retention_counts_net_gain_and_hidden_forgetting_separately(self):
        rows=[row('a','b',0),row('c','d',1),row('e','f',2,'scope24_other_entity')]
        out=paired_retention(rows,[0,0,2],[1,1,2])
        self.assertEqual(out['previous']['correct_before'],out['previous']['correct_after'])
        self.assertEqual(out['previous']['recovered'],1)
        self.assertEqual(out['previous']['regressed'],1)
        self.assertEqual(out['new_scope']['unchanged_prediction'],1)
        with self.assertRaisesRegex(ValueError,'Incomplete'):
            paired_retention(rows,[0],[1])


if __name__=='__main__':unittest.main()
