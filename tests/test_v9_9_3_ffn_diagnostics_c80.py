import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_ffn_diagnostics_c80 import BASE_SHA, SHAPES, STAGES, parse_tile, profile_summary


def profile_fixture():
    sample=dict(profile={**dict.fromkeys(STAGES,10), 'ffn_ns':41,'bigru_ffn_ns':100,'encode_calls':600},output_sha256='a'*64,uncached_encode_pair={'p50_us':123})
    previous=dict(base_sha256=BASE_SHA,input_sha256='b'*64,modes={mode:{'runs':{'candidate':[sample]}} for mode in ('f32','int8')})
    report=dict(base_sha256=BASE_SHA,input_sha256='b'*64,rounds=3,development_only=True,formal_qualification=False,promotion_eligible=False,modes={mode:{'runs':{'baseline':[copy.deepcopy(sample) for _ in range(3)]}} for mode in ('f32','int8')})
    return report,previous


class FfnDiagnosticsTests(unittest.TestCase):
    def test_profile_binds_every_run_to_frozen_output(self):
        report,previous=profile_fixture()
        self.assertAlmostEqual(profile_summary(report,previous)['f32']['fraction_of_ffn']['ffn_gelu_ns'],10/41)
        report['modes']['int8']['runs']['baseline'][2]['output_sha256']='c'*64
        with self.assertRaises(ValueError):profile_summary(report,previous)

    def test_rejects_overlap_and_missing_profile(self):
        report,previous=profile_fixture()
        report['modes']['f32']['runs']['baseline'][1]['profile']['ffn_input_ns']=20
        with self.assertRaises(ValueError):profile_summary(report,previous)
        report,previous=profile_fixture()
        report['modes']['int8']['runs']['baseline'].pop()
        with self.assertRaises(ValueError):profile_summary(report,previous)

    def test_tile_inventory_requires_parity_and_finite_timings(self):
        raw='parity cases 2640\n'+'\n'.join(f'{r},{c},{t},100,90' for r,c in SHAPES for t in (8,16,32,64))
        self.assertEqual(parse_tile(raw)['faster_cases'],24)
        with self.assertRaises(ValueError):parse_tile(raw.replace('2640','2639'))
        with self.assertRaises(ValueError):parse_tile(raw.replace(',100,90',',nan,90',1))
        with self.assertRaises(ValueError):parse_tile(raw.rsplit('\n',1)[0])
