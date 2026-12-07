import json
import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_train_publisher_relations import checked_capture, fixture_capture, fixture_parts, metrics, natural_groups, publisher_rows, run_protocol
from v9_9_3_train_joint_relations import JointHead, targets
from v9_9_3_train_group_relations import eligible
from v9_9_3_prepare_publisher_protocol import prepare
from v9_9_3_relation_review_contract import encoded,sha
from v9_9_3_reconstruct_kit_choice import fingerprint
from test_v9_9_3_publisher_protocol import fixture


def unchanged_trainer(x,b,y,aux,groups):
    torch.manual_seed(104);model=JointHead(x.shape[1]);state={k:v.detach().clone() for k,v in model.state_dict().items()}
    return [({'step':0},state)],torch.zeros(x.shape[1]),torch.ones(x.shape[1])


class PublisherTrainerTests(unittest.TestCase):
    def test_exact_protocol_inventory_and_all_masked(self):
        p,a,*_=fixture();data=json.loads(p);audit=json.loads(a)
        for rr in data['parts'].values():
            for r in rr:r['language']='en'
        p=encoded(data);audit['local_payload_sha256']=sha(p);audit['partitions']={s:dict(inventory_sha256=fingerprint(rr)) for s,rr in data['parts'].items()};a=encoded(audit)
        protocol,_,_=prepare(p,a,{'fixture.json':'a'*64});parts=publisher_rows(p,a,encoded(protocol))
        for s,rows in parts.items():
            self.assertEqual([r['id'] for r in rows],protocol['parts'][s]);self.assertTrue((targets(rows)[1]==-1).all());self.assertEqual(len(natural_groups(rows))*3,len(rows))
        protocol['parts']['fit'].reverse()
        with self.assertRaises(ValueError):publisher_rows(p,a,encoded(protocol))

    def test_incomplete_capture_or_unmasked_supervision_rejected(self):
        rows=fixture_parts()['fit'];used,x,b,ex,pin=fixture_capture('fit',rows)
        with self.assertRaises(ValueError):checked_capture(rows,(used[:-1],x[:-1],b[:-1],[{'id':rows[-1]['id']}],pin))
        with self.assertRaises(ValueError):checked_capture(rows,(used[::-1],x,b,ex,pin))
        rows[0]['aux']['irrelevance']=1
        with self.assertRaises(ValueError):checked_capture(rows,(used,x,b,ex,pin))

    def test_no_eligible_selection_never_extracts_holdout(self):
        calls=[]
        def capture(part,rows):
            calls.append(part)
            if part=='holdout':self.fail('Rejected trial accessed holdout features')
            return fixture_capture(part,rows)
        result=run_protocol(fixture_parts(),capture,trainer=unchanged_trainer)
        self.assertEqual(calls,['fit','selection']);self.assertIsNone(result['selected']);self.assertIsNone(result['holdout']);self.assertFalse(result['holdout_accessed'])

    def test_group_and_individual_retention_cannot_be_exchanged(self):
        rows=fixture_parts()['selection'];y,_=targets(rows);old=torch.nn.functional.one_hot(y,3).float();new=old.clone();g=natural_groups(rows)
        old[g[0,0]]=torch.roll(old[g[0,0]],1);new[g[1,1]]=torch.roll(new[g[1,1]],1)
        m=metrics(rows,old,new);self.assertEqual(m['recovered'],1);self.assertEqual(m['regressed'],1);self.assertEqual(m['gained_groups'],1);self.assertEqual(m['lost_groups'],1);self.assertEqual(m['new_neutral_decisive'],1);self.assertFalse(eligible(m))

    def test_missing_class_and_cross_partition_group_fail(self):
        parts=fixture_parts();rows=parts['fit'];rows[0]['relation']='neutral'
        with self.assertRaises(ValueError):natural_groups(rows)
        parts=fixture_parts();parts['selection'][0]['family']=parts['fit'][0]['family']
        with self.assertRaises(ValueError):run_protocol(parts,lambda *_:self.fail('Overlap must fail before capture'),trainer=unchanged_trainer)


if __name__=='__main__':unittest.main()
