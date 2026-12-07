import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_build_natural_relation_corpus import audit_cache,fold,parse_upstream,partition,review_queue,sha,verify_export


def row(i,p,h,label='entailment'):
    return dict(id=f'assin2_tr_{i}',premise=p,hypothesis=h,entailment=label,similarity=4.0)


class NaturalRelationCorpusTests(unittest.TestCase):
    def test_pinned_original_and_binary_labels(self):
        raw=b'<entailment-corpus><pair id="1" entailment="None" similarity="3.0"><t>A cat sleeps.</t><h>A cat moves.</h></pair></entailment-corpus>'
        manifest=dict(dataset_id='assin2',label_mapping=dict(original_labels=['Entailment','None']),files=[dict(path='train.xml',sha256=sha(raw),bytes=len(raw))],sample_counts=dict(upstream_train=1))
        self.assertEqual(parse_upstream(raw,manifest)['assin2_tr_1']['entailment'],'none')
        with self.assertRaises(ValueError):parse_upstream(raw+b' ',manifest)

    def test_export_must_match_original_and_protected_ids(self):
        a=row(1,'A','B');b=row(2,'C','D','none');upstream={r['id']:r for r in (a,b)}
        self.assertEqual(verify_export([a],[b],[],upstream),{'c','d'})
        with self.assertRaises(ValueError):verify_export([{**a,'entailment':'none'}],[b],[],upstream)
        with self.assertRaises(ValueError):verify_export([a],[a],[],upstream)

    def test_source_labels_not_promoted_to_three_way(self):
        original=[row(1,'A','B','none')]
        cached=[dict(source='assin2_tr',state='A',proposition='B',gold_relation='NEUTRAL'),dict(source='assin2_tr',state='A',proposition='B',gold_relation='CONTRADICTION'),dict(source='kit_jev_dev_noul',state='A',proposition='B',gold_relation='CONTRADICTION')]
        _,d=audit_cache(cached,original)
        self.assertEqual([x['disposition'] for x in d],['verified_binary_source','quarantined_source_or_label_mismatch','quarantined_task_boolean_not_nli'])

    def test_connected_components_exclusion_dedup_and_review(self):
        rows=[row(1,'shared','first'),row(2,'shared','second','none'),row(3,'second','third'),row(4,'shared','first'),row(5,'protected','discard'),row(6,'conflict','same'),row(7,'conflict','same','none')]
        rows += [row(i,f'independent premise {i}',f'independent hypothesis {i}') for i in range(8,40)]
        parts,counts=partition(rows,{'protected'})
        self.assertEqual(counts['protected_text_overlap'],1);self.assertEqual(counts['duplicate_normalized_pair_rows'],1);self.assertEqual(counts['conflicting_normalized_label_rows'],2)
        byid={r['id']:(s,r) for s,rr in parts.items() for r in rr}
        self.assertEqual(byid['assin2_tr_1'][0],byid['assin2_tr_2'][0]);self.assertEqual(byid['assin2_tr_2'][0],byid['assin2_tr_3'][0])
        self.assertEqual(byid['assin2_tr_1'][1]['upstream_ids'],['assin2_tr_1','assin2_tr_4'])
        self.assertIsNone(byid['assin2_tr_2'][1]['three_way_relation']);self.assertIsNone(byid['assin2_tr_2'][1]['explicit_contradiction']);self.assertIsNone(byid['assin2_tr_2'][1]['irrelevance'])
        q=review_queue(parts);self.assertEqual(len(q),1);self.assertIsNone(q[0]['relation_labels']);self.assertEqual(q[0]['status'],'pending_independent_review')
        self.assertEqual(fold('  AÇÃO! '),'acao')


if __name__=='__main__':unittest.main()
