import json
import unittest

from v9_9_3_audit_dev_partitions import ROOT
from v9_9_3_assin2_grouped_complementarity import SOURCES, analyze, encode, summarize, verify_report


class ComplementarityTests(unittest.TestCase):
    def test_oracle_is_not_ensemble_and_unanimity_can_abstain(self):
        rows = [dict(label=1, base=.1, soft_alignment=.9, distributional=.1),
                dict(label=0, base=.1, soft_alignment=.2, distributional=.3),
                dict(label=0, base=.9, soft_alignment=.9, distributional=.9)]
        result = summarize(rows)
        self.assertEqual(result['oracle_correct'], 2)
        self.assertEqual(result['heads']['equal_mean']['correct'], 1)
        self.assertEqual(result['all_wrong'], 1)
        self.assertEqual(result['unanimous']['accepted'], 2)
        self.assertEqual(result['unanimous']['far'], .5)

    def test_empty_unanimity_is_not_perfect_accuracy(self):
        result = summarize([dict(label=1, base=.1, soft_alignment=.9, distributional=.2)])
        self.assertIsNone(result['unanimous']['selective_accuracy'])
        self.assertIsNone(result['unanimous']['far'])

    def test_committed_inventory_and_tampering(self):
        audit = ROOT/'data/audit/v9/v9.9.3'
        inputs = [(audit/n).read_bytes() for n in SOURCES]
        raw = (audit/'assin2-grouped-complementarity-v1.json').read_bytes()
        report = verify_report(raw, *inputs)
        self.assertEqual(report['families'], 819)
        self.assertEqual(report['overall']['heads']['base']['rows'], 5370)
        self.assertEqual(report['overall']['oracle_correct']+report['overall']['all_wrong'], 5370)
        self.assertEqual(report['family_improved']+report['family_regressed']+report['family_unchanged'], 819)
        for field, value in [('promotion_eligible', True), ('family_regressed', -1)]:
            mutated = json.loads(raw)
            mutated[field] = value
            with self.assertRaises(ValueError):
                verify_report(encode(mutated), *inputs)
        self.assertEqual(report, analyze(*inputs))


if __name__ == '__main__':
    unittest.main()
