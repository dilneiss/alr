import copy
import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_inner_split_c133 import (prepare, split_classes, validate, role_document,
    canonical_role_digests, verify_role_document, digest, PINS, ROOT)


class InnerSplitTests(unittest.TestCase):
    def test_registered_pins_match_historical_inventory(self):
        history = json.loads((ROOT / 'data/audit/v9/v9.9.3/token-interaction-c100.json').read_text(encoding='utf8'))
        self.assertEqual(len(PINS), 6)
        for path, pin in PINS.items():
            with self.subTest(path=path):
                self.assertRegex(pin, r'\A[0-9a-f]{64}\Z')
                if path == 'target/c100-token-interaction/train-inventory.json':
                    expected = history['files']['train-inventory.json']
                else:
                    expected = history['inputs'][path]
                self.assertEqual(pin, expected)

    def setUp(self):
        labels = [f'class{i}' for i in range(10)]
        self.registry = {'d':dict(train_intents=labels,calibration_intents=['cal'],unseen_eval_intents=['eval'])}
        descriptions = {label:dict(primary=f'{label} primary',paraphrase=f'{label} alternate') for label in labels}
        rows = [dict(id=f'{label}-{i}',label=label,text=f'{label} query {i}',is_oos=False) for label in labels for i in range(4)]
        self.domains = {'d':(rows,descriptions)}
        self.allowed = {r['text'] for r in rows}

    def test_order_invariant_class_disjoint(self):
        original,_ = prepare(self.registry,self.allowed,self.domains,2)
        rows,desc = self.domains['d']
        reversed_input,_ = prepare(self.registry,self.allowed,{'d':(rows[::-1],desc)},2)
        self.assertEqual(original,reversed_input)
        self.assertEqual(len(original['inner-fit']),8)
        self.assertEqual(len(original['inner-selection']),2)
        validate(original)

    def test_cross_class_query_collision_removed(self):
        rows,_ = self.domains['d']
        rows[0]['text']='shared exact query';rows[4]['text']='SHARED EXACT QUERY!'
        self.allowed.update([rows[0]['text'],rows[4]['text']])
        result,discarded = prepare(self.registry,self.allowed,self.domains,2)
        self.assertEqual(discarded,2)
        self.assertTrue(all('shared exact query' not in r['text'].lower() for groups in result.values() for g in groups for r in g['queries']))

    def test_ambiguous_description_fails_closed(self):
        _,desc=self.domains['d'];desc['class1']['primary']=desc['class0']['primary']
        with self.assertRaisesRegex(ValueError,'description collision'):
            prepare(self.registry,self.allowed,self.domains,2)

    def test_registered_overlap_and_insufficient_samples_rejected(self):
        bad=copy.deepcopy(self.registry);bad['d']['calibration_intents'].append('class0')
        with self.assertRaisesRegex(ValueError,'registered class overlap'):
            prepare(bad,self.allowed,self.domains,2)
        with self.assertRaisesRegex(ValueError,'insufficient clean rows'):
            prepare(self.registry,self.allowed,self.domains,5)

    def test_tampered_partition_rejected(self):
        result,_=prepare(self.registry,self.allowed,self.domains,2)
        result['inner-selection'].append(result['inner-fit'][0])
        with self.assertRaisesRegex(ValueError,'class repeated'):
            validate(result)

    def test_duplicate_normalized_query_with_new_id_rejected(self):
        result,_=prepare(self.registry,self.allowed,self.domains,2)
        queries=result['inner-fit'][0]['queries']
        queries[1]['text']=queries[0]['text'].upper()+'!'
        with self.assertRaisesRegex(ValueError,'duplicate normalized query'):
            validate(result)

    def test_rehashed_role_substitutions_rejected(self):
        result,_=prepare(self.registry,self.allowed,self.domains,2)
        expected=canonical_role_digests(result)
        doc=role_document('inner-fit',result['inner-fit'])
        self.assertEqual(verify_role_document(doc,'inner-fit',expected),result['inner-fit'])
        for field in ('text','id','description','order'):
            changed=copy.deepcopy(doc)
            if field in ('text','id'):
                changed['classes'][0]['queries'][0][field]='substituted'
            elif field=='description':
                changed['classes'][0]['descriptions']['primary']='substituted'
            else:
                changed['classes'].reverse()
            forged={**expected,'inner-fit':digest(changed)}
            self.assertNotEqual(forged,expected)
            with self.assertRaisesRegex(ValueError,'canonical role content mismatch'):
                verify_role_document(changed,'inner-fit',expected)
        with self.assertRaisesRegex(ValueError,'role mismatch'):
            verify_role_document(doc,'inner-selection',expected)
