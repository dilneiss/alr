import copy
import hashlib
import json
import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_build_factual_specialist import compose


def encode(spec):
    meta=json.dumps(spec).encode()
    section=struct.pack("<I",len(meta))+meta+b"\x01\x02"
    raw=b"ALRSR1\0\0"+struct.pack("<HI",1,len(section))+section
    return raw+hashlib.sha256(raw).digest()


def fixture():
    return {"repr_version":7,"provenance":{},"v95":{"model_tag":"base","w_nli":[[1],[2],[3]],"b_nli":[0,0,0],"noul_cal":{"temp":1},"score_head":{"pair_temp":1},"v96":{"noul_cross":{"xa_proj":1},"accept_threshold_v96":0.5}}}


class FactualCompositionTests(unittest.TestCase):
    def test_preserves_legacy_and_marks_new_format(self):
        base=fixture(); donor=copy.deepcopy(base)
        donor["v95"]["w_nli"][0]=[7]
        donor["v95"]["v96"]["noul_cross"]["xa_proj"]=2
        raw=compose(encode(base),encode(donor))
        ver,section_size,n=struct.unpack_from("<HII",raw,8)
        self.assertEqual(ver,2); self.assertEqual(section_size,len(raw)-46)
        self.assertTrue(n&0x80000000)
        n &=0x7fffffff
        spec=json.loads(raw[18:18+n]); v=spec["v95"]
        self.assertEqual(v["w_nli"],base["v95"]["w_nli"])
        self.assertEqual(v["v96"]["noul_cross"],base["v95"]["v96"]["noul_cross"])
        self.assertEqual(v["v96"]["factual_relation"]["w_nli"],donor["v95"]["w_nli"])
        self.assertEqual(raw[18+n:-32],b"\x01\x02")
        self.assertEqual(hashlib.sha256(raw[:-32]).digest(),raw[-32:])

    def test_rejects_shared_calibration_and_invalid_integrity(self):
        base=fixture(); donor=copy.deepcopy(base)
        donor["v95"]["noul_cal"]["temp"]=0.1
        with self.assertRaisesRegex(ValueError,"operating points"):
            compose(encode(base),encode(donor))
        with self.assertRaisesRegex(ValueError,"integrity"):
            compose(encode(base),encode(base)[:-1]+b"x")


if __name__=="__main__": unittest.main()
