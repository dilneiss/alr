import sys
import unittest
from pathlib import Path

import torch

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_train_joint_relations import AUX,AUTHORED_FIT,REPORT,JointHead,masked_loss,publisher_parts,smoke_rows,targets,validate_partitions
from v9_9_3_relation_review_contract import encoded,sha
from v9_9_3_reconstruct_kit_choice import fingerprint


def publisher_fixture():
    parts={s:[dict(id=s+'-1',family=s,language='en',premise=s+' premise',hypothesis=s+' hypothesis',annotated_relation='neutral')] for s in ('fit','holdout')}
    p=encoded(dict(development_only=True,formal_qualification=False,source_file_sha256='a'*64,source_manifest_sha256='b'*64,parts=parts))
    a=encoded(dict(formal_qualification=False,local_payload_sha256=sha(p),source_sha256='a'*64,source_manifest_sha256='b'*64,partitions={s:dict(inventory_sha256=fingerprint(rr)) for s,rr in parts.items()}))
    rights=b'Synthetic test fixture only, not actual permission.'
    receipt=encoded(dict(schema=1,payload_sha256=sha(p),registry_sha256='c'*64,registered_text_exclusion_passed=True))
    approval=dict(schema=1,scope='publisher_nli_development_only',payload_sha256=sha(p),audit_sha256=sha(a),rights_document_sha256=sha(rights),exclusion_receipt_sha256=sha(receipt),local_training_allowed=True)
    return p,a,approval,rights,receipt


class JointRelationTests(unittest.TestCase):
    def test_authored_partitions_and_neutral_distinction(self):
        parts={'fit':smoke_rows(AUTHORED_FIT),'holdout':smoke_rows(REPORT)};validate_partitions(parts)
        self.assertEqual(len(parts['fit']),120);self.assertEqual(len(parts['holdout']),80)
        for rows in parts.values():
            self.assertTrue(any(r['relation']=='neutral' and r['aux']['irrelevance']==0 for r in rows))
            self.assertTrue(any(r['relation']=='neutral' and r['aux']['irrelevance']==1 for r in rows))
        self.assertTrue(all(r['aux']['observed']==0 for r in parts['fit'] if r['kind']=='uncertain'))

    def test_missing_auxiliary_labels_do_not_backpropagate(self):
        relation=torch.zeros(3,3,requires_grad=True);aux=torch.randn(3,len(AUX),requires_grad=True)
        y=torch.tensor([0,1,2]);a=torch.full((3,len(AUX)),-1.)
        masked_loss(relation,aux,y,a).backward();self.assertIsNone(aux.grad)
        relation.grad=None;a[0,2]=1;masked_loss(relation,aux,y,a).backward()
        self.assertTrue(torch.count_nonzero(aux.grad)==1);self.assertNotEqual(float(aux.grad[0,2]),0.)

    def test_initial_relation_residual_preserves_baseline(self):
        model=JointHead(8);x=torch.randn(3,8);b=torch.softmax(torch.randn(3,3),-1)
        out,_=model(x,b);torch.testing.assert_close(out.softmax(-1),b)

    def test_publisher_approval_and_masks(self):
        p,a,approval,rights,receipt=publisher_fixture();raw=encoded(approval)
        parts=publisher_parts(p,a,raw,sha(raw),rights,receipt)
        y,aux=targets(parts['fit']);self.assertEqual(y.tolist(),[1]);self.assertTrue((aux==-1).all())
        with self.assertRaises(ValueError):publisher_parts(p,a,raw,'0'*64,rights,receipt)
        with self.assertRaises(ValueError):publisher_parts(p,a,raw,sha(raw),rights+b'changed',receipt)
        with self.assertRaises(ValueError):publisher_parts(p,a,raw,sha(raw),rights,receipt+b' ')
        approval['local_training_allowed']=False;raw=encoded(approval)
        with self.assertRaises(ValueError):publisher_parts(p,a,raw,sha(raw),rights,receipt)

    def test_overlap_and_label_inconsistency_rejected(self):
        parts={'fit':smoke_rows(AUTHORED_FIT),'holdout':smoke_rows(REPORT)}
        parts['holdout'][0]['premise']=parts['fit'][0]['premise']
        with self.assertRaises(ValueError):validate_partitions(parts)
        parts={'fit':smoke_rows(AUTHORED_FIT),'holdout':smoke_rows(REPORT)};parts['fit'][0]['aux']['irrelevance']=1
        with self.assertRaises(ValueError):validate_partitions(parts)


if __name__=='__main__':unittest.main()
