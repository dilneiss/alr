import sys
import unittest
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"scripts"))
from v9_9_3_expanded_corpus_c161 import expand

class ExpandedCorpusTests(unittest.TestCase):
    def test_excludes_ambiguous_disallowed_and_holdout(self):
        registry={"d":dict(train_intents=["a","b"],calibration_intents=["c"],unseen_eval_intents=["z"],excluded_train_ids=["7"])}
        desc={"a":{"primary":"a desc","paraphrase":"a alternate"},"b":{"primary":"b desc","paraphrase":"b alternate"}}
        records=[dict(id=str(i),label=l,text=t,is_oos=False) for i,l,t in [(1,"a","first"),(2,"a","FIRST"),(3,"a","extra"),(4,"a","ambiguous"),(5,"b","ambiguous"),(6,"b","holdout"),(7,"a","excluded"),(8,"a","not allowed"),(9,"c","calibration")]]
        allowed={r["text"] for r in records if r["id"]!="8"}
        fit=[dict(domain="d",label="a",descriptions=desc["a"],queries=[dict(id="2",text="FIRST")])]
        self.assertEqual(expand(registry,allowed,{"d":(records,desc)},fit)[0]["queries"],[dict(id="2",text="FIRST"),dict(id="3",text="extra")])
    def test_duplicate_identity_rejected(self):
        registry={"d":dict(train_intents=["a"],calibration_intents=[],unseen_eval_intents=[])}
        row=dict(id="1",label="a",text="query",is_oos=False)
        with self.assertRaises(ValueError):
            expand(registry,{"query"},{"d":([row,row],{"a":{"primary":"a","paraphrase":"b"}})},[])

if __name__=="__main__":unittest.main()
