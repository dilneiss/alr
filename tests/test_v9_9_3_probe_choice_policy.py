import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_probe_choice_policy import remove_policy


class ChoicePolicyProbeTests(unittest.TestCase):
    def test_preserves_batch_and_original_input(self):
        request = {'evidence': [{'id': 'fact', 'source_type': 'record'}, {'id': 'rule', 'source_type': 'policy_document'}], 'questions': {'a': {'type': 'choice'}, 'b': {'type': 'noul'}}, 'profile': 'balanced'}
        original = copy.deepcopy(request)
        variant, removed = remove_policy(request)
        self.assertEqual(request, original)
        self.assertEqual(removed, ['rule'])
        self.assertEqual(variant['evidence'], [original['evidence'][0]])
        self.assertEqual(variant['questions'], original['questions'])
        self.assertEqual(variant['profile'], original['profile'])

    def test_refuses_empty_evidence(self):
        with self.assertRaisesRegex(ValueError, 'no evidence'):
            remove_policy({'evidence': [{'id': 'rule', 'source_type': 'policy_document'}]})


if __name__ == '__main__':
    unittest.main()
