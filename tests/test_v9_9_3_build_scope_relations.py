import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_build_scope_relations import build,extend,key
from v9_9_3_relation_training_data import fingerprint


class ScopeRelationTests(unittest.TestCase):
    def test_disjoint_families_and_explicit_neutral_labels(self):
        train,held=build('train'),build('holdout')
        self.assertEqual(len(train),960)
        self.assertEqual(len(held),480)
        self.assertFalse({r['family'] for r in train}&{r['family'] for r in held})
        self.assertFalse({key(r[k]) for r in train for k in ('state','proposition')}&{key(r[k]) for r in held for k in ('state','proposition')})
        for rows in (train,held):
            self.assertEqual(len(rows),len({(r['state'],r['proposition']) for r in rows}))
            self.assertEqual(set(Counter(r['label'] for r in rows)),{0,1,2})
            self.assertTrue(all(r['label']==1 for r in rows if r['kind'] in ('scope24_uncertain','scope24_uncertain_opposite','scope24_other_entity','scope24_conditional','scope24_multi_entity_unknown')))

    def test_extends_without_replacing_old_rows(self):
        old=[dict(state='A bird flies.',proposition='An animal flies.',label=0,kind='old',family='old',split='train')]
        base=dict(train=old,holdout=[],train_sha256=fingerprint(old),holdout_sha256=fingerprint([]),development_only=True,formal_qualification=False,limitations=[])
        report=extend(base)
        self.assertEqual(report['train'][0],old[0])
        self.assertEqual(len(report['train']),961)
        self.assertFalse(report['formal_qualification'])
        base['train_sha256']='invalid'
        with self.assertRaisesRegex(ValueError,'lineage'):extend(base)


if __name__=='__main__':unittest.main()
