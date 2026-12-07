import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_prepare_publisher_protocol import prepare,screen,split_components,text_key,encoded,sha,fingerprint
from v9_9_3_admit_publisher_protocol import admit


def fixture():
    rows=[]
    for i in range(30):
        for label in ('entailment','neutral','contradiction'):
            rows.append(dict(id=f'{i}-{label}',family=fingerprint(['family',i]),group=fingerprint(['group',i]),premise=f'Premise {i}',hypothesis=f'Hypothesis {i} {label}',annotated_relation=label,same_entity=None,same_predicate=None,explicit_contradiction=None,irrelevance=None,information_state=None,independently_reviewed=False))
    parts={'fit':rows[:75],'holdout':rows[75:]}
    payload=encoded(dict(development_only=True,formal_qualification=False,training_approved=False,source_file_sha256='a'*64,source_manifest_sha256='b'*64,parts=parts))
    audit=encoded(dict(training_approved=False,local_payload_sha256=sha(payload),source_sha256='a'*64,source_manifest_sha256='b'*64,partitions={s:dict(inventory_sha256=fingerprint(rr)) for s,rr in parts.items()}))
    files={'one.json':b'{"text":"Something else"}','two.jsonl':b'{"text":"Another item"}\n'};pins={p:sha(raw) for p,raw in files.items()}
    protocol,request,_=prepare(payload,audit,pins);pr,req=encoded(protocol),encoded(request)
    local=encoded(dict(protocol_sha256=sha(pr),exclusion_request_sha256=sha(req),registry_sha256=request['registry_sha256'],local_screen=screen(request,files.__getitem__)))
    rights=b'Fixture only, not an actual approval.'
    receipt=dict(schema=1,scope='independent_registered_text_exclusion',request_sha256=sha(req),payload_sha256=sha(payload),protocol_sha256=sha(pr),registry_sha256=request['registry_sha256'],custodian_id='fixture',independence_attestation_sha256='c'*64,registered_text_exclusion_passed=True,files={p:dict(source_sha256=v,coverage_attested=True,matching_candidate_keys=0) for p,v in pins.items()})
    authority=dict(schema=1,scope='publisher_nli_c64_development_only',payload_sha256=sha(payload),source_audit_sha256=sha(audit),protocol_sha256=sha(pr),exclusion_request_sha256=sha(req),local_audit_sha256=sha(local),rights_document_sha256=sha(rights),exclusion_receipt_sha256=sha(encoded(receipt)),local_training_allowed=True)
    return payload,audit,pr,req,local,authority,rights,receipt,pins,files


class PublisherProtocolTests(unittest.TestCase):
    def test_split_preserves_holdout_and_complete_groups(self):
        p,a,pr,req,*_=fixture();data=json.loads(p);parts=split_components(data)
        self.assertEqual(parts['holdout'],data['parts']['holdout'])
        self.assertEqual(sum(map(len,parts.values())),90)
        self.assertEqual(json.loads(pr)['auxiliary_supervision'],'all_masked')
        self.assertNotIn('Premise',req.decode())
        self.assertNotIn('entailment',req.decode())

    def test_overlap_blocks_and_does_not_expose_matching_keys(self):
        p,a,_,_,_,_,_,_,_,files=fixture();files['one.json']=b'{"input":"PREMISE 0!"}'
        _,req,_=prepare(p,a,{k:sha(v) for k,v in files.items()});report=screen(req,files.__getitem__)
        self.assertFalse(report['local_exact_screen_zero_overlap']);self.assertEqual(report['unique_matching_candidate_keys'],1)
        self.assertFalse(report['registered_text_exclusion_passed']);self.assertNotIn(text_key('Premise 0'),json.dumps(report))

    def test_registry_mutation_and_group_incompleteness_fail(self):
        p,a,pr,req,_,_,_,_,pins,files=fixture();files['one.json']+=b' '
        with self.assertRaises(ValueError):screen(json.loads(req),files.__getitem__)
        d=json.loads(p);d['parts']['fit'].pop()
        with self.assertRaises(ValueError):split_components(d)

    def test_admission_binds_all_documents_and_does_not_export(self):
        p,a,pr,req,l,authority,rights,receipt,pins,_=fixture();ar=encoded(authority);rr=encoded(receipt)
        result=admit(p,a,pr,req,l,ar,sha(ar),rights,rr,pins)
        self.assertFalse(result['training_artifact_exported']);self.assertFalse(result['formal_qualification'])
        for altered in (rights+b' ',b''):
            with self.assertRaises(ValueError):admit(p,a,pr,req,l,ar,sha(ar),altered,rr,pins)
        with self.assertRaises(ValueError):admit(p,a,pr,req,l,ar,'0'*64,rights,rr,pins)

    def test_custodian_cannot_omit_file_or_accept_overlap(self):
        p,a,pr,req,l,authority,rights,receipt,pins,_=fixture()
        for mutation in ('missing','overlap'):
            r=json.loads(encoded(receipt))
            if mutation=='missing':r['files'].pop('one.json')
            else:r['files']['one.json']['matching_candidate_keys']=1
            rr=encoded(r);ar=encoded({**authority,'exclusion_receipt_sha256':sha(rr)})
            with self.assertRaises(ValueError):admit(p,a,pr,req,l,ar,sha(ar),rights,rr,pins)


if __name__=='__main__':unittest.main()
