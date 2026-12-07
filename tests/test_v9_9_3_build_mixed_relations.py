import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_build_mixed_relations import mixed, key
from v9_9_3_relation_training_data import fingerprint


class MixedRelationTests(unittest.TestCase):
    def corpus(self):
        rows = [
            {'state':'Um cachorro corre.', 'proposition':'Um animal corre.', 'gold_relation':'ENTAILMENT', 'source':'assin2_tr'},
            {'state':'Um animal corre.', 'proposition':'Uma casa existe.', 'gold_relation':'NEUTRAL', 'source':'assin2_tr'},
            {'state':'Uma pessoa nada.', 'proposition':'Uma pessoa se move.', 'gold_relation':'ENTAILMENT', 'source':'assin2_tr_full'},
        ]
        return {'factual_nli_train':rows,'factual_nli_inventory_sha256':fingerprint(rows),'development_only':True}

    def test_split_is_text_disjoint_and_negation_only_derives_from_entailment(self):
        corpus=self.corpus(); report=mixed(corpus)
        self.assertEqual(report,mixed(corpus))
        train,held=report['train'],report['holdout']
        self.assertFalse({key(r[k]) for r in train for k in ('state','proposition')} & {key(r[k]) for r in held for k in ('state','proposition')})
        derived=[r for r in train+held if r['kind'].startswith('derived_')]
        self.assertEqual(len(derived),4)
        self.assertTrue(all(r['label']==2 for r in derived))
        self.assertFalse(any('Uma casa existe' in r['proposition'] or 'Uma casa existe' in r['state'] for r in derived))
        self.assertFalse(report['formal_qualification'])

    def test_rejects_unregistered_source_and_mismatched_digest(self):
        c=self.corpus();c['factual_nli_train'][0]['source']='v96_score_nli_con'
        with self.assertRaisesRegex(ValueError,'lineage'): mixed(c)
        c['factual_nli_inventory_sha256']=fingerprint(c['factual_nli_train'])
        with self.assertRaisesRegex(ValueError,'source'): mixed(c)


if __name__=='__main__':unittest.main()
