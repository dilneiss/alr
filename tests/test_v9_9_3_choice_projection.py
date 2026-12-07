import hashlib
import json
import struct
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_build_choice_projection import compose


def artifact(projection_value,threshold=0.7):
    spec={'v95':{'sent_proj':{'rows':2,'cols':2,'data':[projection_value]*4},'sent_bias':[0.,0.],'v96':{'accept_threshold_v96':threshold},'model_tag':'test'},'provenance':{}}
    meta=json.dumps(spec).encode();body=struct.pack('<I',len(meta))+meta+b'weights'
    raw=b'ALRSR1\0\0'+struct.pack('<HI',1,len(body))+body
    return raw+hashlib.sha256(raw).digest()


class ChoiceProjectionTests(unittest.TestCase):
    def test_original_projection_preserved_and_new_container_marked(self):
        raw=compose(artifact(1),artifact(2));version,size,marker=struct.unpack_from('<HII',raw,8)
        self.assertEqual(version,3);self.assertEqual(size,len(raw)-46)
        self.assertTrue(marker&0x40000000)
        spec=json.loads(raw[18:18+(marker&0x3fffffff)])['v95']
        self.assertEqual(spec['sent_proj']['data'],[1]*4)
        self.assertEqual(spec['v96']['choice_projection']['projection']['data'],[2]*4)
        self.assertEqual(spec['v96']['accept_threshold_v96'],.7)

    def test_operating_point_changes_rejected(self):
        with self.assertRaisesRegex(ValueError,'operating points'):compose(artifact(1),artifact(2,.6))


if __name__=='__main__':unittest.main()
