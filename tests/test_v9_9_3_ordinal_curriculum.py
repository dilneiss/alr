import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_build_ordinal_curriculum import build,validate


class OrdinalCurriculumTests(unittest.TestCase):
    def test_family_split_and_level_balance(self):
        train,held=build('train'),build('holdout');validate(train,held)
        self.assertEqual(len(train),192)
        self.assertEqual(len(held),96)
        self.assertEqual(Counter(r['gold_level'] for r in train),{i:48 for i in range(4)})
        self.assertEqual(Counter(r['gold_level'] for r in held),{i:24 for i in range(4)})
        self.assertEqual(len({r['observation_id'] for r in train}),96)
        self.assertEqual(len({r['observation_id'] for r in held}),48)

    def test_rejects_family_or_text_overlap(self):
        train,held=build('train'),build('holdout')
        with self.assertRaisesRegex(ValueError,'families'):validate(train,held+[train[0]])
        with self.assertRaisesRegex(ValueError,'texts'):validate(train,held+[dict(train[0],family='other')])


if __name__=='__main__':unittest.main()
