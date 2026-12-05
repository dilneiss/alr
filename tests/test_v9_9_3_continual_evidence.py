"""Adversarial checks for paired continual evidence extraction."""
import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_eval_continual import extract_evidence, pair_cases


class ContinualEvidenceTests(unittest.TestCase):
    def fixture(self):
        case = {'id': 'q', 'text_sha256': 'a' * 64, 'gold': 'x',
                'prediction': 'x', 'resolved': True}
        view = {'adapter_active': True, 'cases': [case]}
        keys = ('domain_a_after_a', 'domain_a_after_b', 'domain_a_after_c',
                'domain_b_after_b', 'domain_b_after_c', 'domain_c_after_c',
                'prior_initial', 'prior_after_c', 'prior_before_restart', 'prior_after_restart')
        stream = [{'id': 'q', 'text_sha256': 'a' * 64, 'decision': 'x',
                   'abstention': False, 'confidence': 0.9, 'reason_codes': ['learned'],
                   'generation': 1}]
        return {'candidate_sha256': 'b' * 64,
                'forgetting': {key: copy.deepcopy(view) for key in keys},
                'continual': {'persistence_and_governance': {
                    'restart_cases_before': copy.deepcopy(stream),
                    'restart_cases_after': copy.deepcopy(stream),
                    'restart_active_adapter_before': True, 'restart_active_adapter_after': True}}}

    def test_active_adapters_are_required_for_credit(self):
        raw = self.fixture()
        good = extract_evidence(raw)
        self.assertEqual(good['diagnostics']['forgetting_max_drop'], 0)
        self.assertEqual(good['diagnostics']['restart_exact'], 1)
        self.assertEqual(good['eligible_for_qualification_review'], {'G12': True, 'G13': True})
        raw['forgetting']['domain_b_after_b']['adapter_active'] = False
        raw['continual']['persistence_and_governance']['restart_active_adapter_after'] = False
        bad = extract_evidence(raw)
        self.assertEqual(bad['eligible_for_qualification_review'], {'G12': False, 'G13': False})

    def test_modified_confidence_breaks_restart_parity(self):
        raw = self.fixture()
        raw['continual']['persistence_and_governance']['restart_cases_after'][0]['confidence'] = 0.900000001
        self.assertEqual(extract_evidence(raw)['diagnostics']['restart_exact'], 0)

    def test_gold_or_query_substitution_fails(self):
        raw = self.fixture()['forgetting']
        raw['domain_a_after_b']['cases'][0]['gold'] = 'different'
        with self.assertRaises(ValueError):
            pair_cases('A_B', raw['domain_a_after_a'], raw['domain_a_after_b'])

    def test_dropped_question_fails(self):
        raw = self.fixture()['forgetting']
        raw['domain_a_after_b']['cases'] = []
        with self.assertRaises(ValueError):
            pair_cases('A_B', raw['domain_a_after_a'], raw['domain_a_after_b'])


if __name__ == '__main__':
    unittest.main()
