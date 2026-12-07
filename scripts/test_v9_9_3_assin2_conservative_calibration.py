import json
import unittest
from pathlib import Path

from v9_9_3_assin2_conservative_calibration import wilson, verify_report


class ConservativeCalibrationTests(unittest.TestCase):
    def test_wilson_margin(self):
        self.assertLess(wilson(4,487)[1],.02)
        self.assertGreater(wilson(5,487)[1],.02)
        self.assertAlmostEqual(wilson(0,100)[0],0.)
        self.assertAlmostEqual(wilson(100,100)[1],1.)
        for successes,total in ((0,0),(2,1),(-1,3),(True,2)):
            with self.assertRaises(ValueError):wilson(successes,total)

    def test_committed_evidence_and_rejected_verdicts(self):
        audit=Path(__file__).resolve().parents[1]/'data/audit/v9/v9.9.3'
        prior=(audit/'assin2-relation-interactions-v1.json').read_bytes()
        raw=(audit/'assin2-conservative-calibration-v1.json').read_bytes()
        result=verify_report(raw,prior)
        expected={'structural':{'far_margin':279,'far_and_precision_margins':270},'nonlinear':{'far_margin':294,'far_and_precision_margins':290}}
        for head,methods in expected.items():
            for method,count in methods.items():
                self.assertEqual(result[head][method]['validation']['correct_accepted'],count)
                self.assertFalse(result[head][method]['diagnostic_improvement'])
        report=json.loads(raw);report['runs']['nonlinear']['far_margin']['policy']['positive']=.99
        with self.assertRaises(ValueError):verify_report(json.dumps(report).encode(),prior)


if __name__=='__main__':
    unittest.main()
