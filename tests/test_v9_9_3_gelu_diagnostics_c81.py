import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_gelu_diagnostics_c81 import BASE_SHA, MIXES, PARITY_CASES, parse_micro, summarize


def fixture():
    d = dict(total=100, nonfinite=0, magnitude=[0,50,30,10,5,3,1,1,0,0],negative_saturated=1,positive_saturated=0,saturation_mismatches=0)
    run = dict(output_sha256='a'*64,profile=dict(encode_calls=600,gelu_distribution=d))
    report = dict(base_sha256=BASE_SHA,input_sha256='b'*64,rounds=1,development_only=True,formal_qualification=False,promotion_eligible=False,modes={m:{'runs':{'baseline':[copy.deepcopy(run)]}} for m in ('f32','int8')})
    return report,copy.deepcopy(report)


class GeluDiagnosticsTests(unittest.TestCase):
    def test_distribution_counts_and_output_binding(self):
        report,old=fixture()
        self.assertEqual(summarize(report,old)['f32']['saturation_fraction'],.01)
        report['modes']['int8']['runs']['baseline'][0]['output_sha256']='c'*64
        with self.assertRaises(ValueError):summarize(report,old)

    def test_rejects_incomplete_distribution_and_mismatch(self):
        report,old=fixture();d=report['modes']['f32']['runs']['baseline'][0]['profile']['gelu_distribution'];d['total']+=1
        with self.assertRaises(ValueError):summarize(report,old)
        report,old=fixture();d=report['modes']['int8']['runs']['baseline'][0]['profile']['gelu_distribution'];d['saturation_mismatches']=1
        with self.assertRaises(ValueError):summarize(report,old)

    def test_rejects_missing_parity_or_invalid_timing(self):
        raw=f'parity,{PARITY_CASES}\n'+'\n'.join(f'{i},10,8' for i in MIXES)
        self.assertEqual(parse_micro(raw)['rows'][0]['speedup'],1.25)
        with self.assertRaises(ValueError):parse_micro(raw.replace(f'parity,{PARITY_CASES}','parity,1'))
        with self.assertRaises(ValueError):parse_micro(raw.replace(',10,8',',10,nan',1))
        with self.assertRaises(ValueError):parse_micro(raw.rsplit('\n',1)[0])
