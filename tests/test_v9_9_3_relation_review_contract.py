import sys
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'scripts'))
from v9_9_3_import_snli import select_groups
from v9_9_3_relation_review_contract import audit_admission,encoded,make_packets,read_json,validate_labels,sha


def labels(relation='neutral'):
    return dict(relation=relation,same_entity='yes',same_predicate='yes',polarity={'neutral':'undetermined','entailment':'support','contradiction':'refute','unknown':'undetermined'}[relation],information_state='observed',explicit_contradiction='yes' if relation=='contradiction' else 'no',irrelevance='no')


def fixture():
    flags=dict(development_only=True,formal_qualification=False,training_approved=False)
    a=dict(id='a',family='a',premise='A person is seated.',hypothesis='A person is resting.',language='en')
    b=dict(id='b',family='b',premise='The door is shut.',hypothesis='The door is open.',language='en')
    c60={**flags,'parts':{'fit':[a],'holdout':[]},'review_queue':[dict(entailment_ids=['a'],non_entailment_ids=[])]}
    snli={**flags,'parts':{'fit':[],'holdout':[b]}}
    packet,ledger=make_packets(c60,snli,{'assin2':'a'*64,'snli':'b'*64});pr,lr=encoded(packet),encoded(ledger)
    reviews={}
    for name in ('fixture_a','fixture_b'):
        reviews[name]=encoded(dict(schema=1,packet_sha256=sha(pr),reviewer_id=name,human_review_attested=True,rows=[dict(task_id=t['task_id'],text_sha256=t['text_sha256'],labels=labels(),rationale='Synthetic test only.') for t in packet['tasks']]))
    authority=dict(schema=1,packet_sha256=sha(pr),ledger_sha256=sha(lr),independence_attestation_sha256='c'*64,exclusion_receipt=dict(packet_sha256=sha(pr),registry_sha256='d'*64,receipt_sha256='e'*64,registered_text_exclusion_passed=True),rights={s:dict(source_payload_sha256=p,approval_document_sha256='f'*64,local_training_allowed=True) for s,p in ledger['source_pins'].items()},reviewers=[dict(reviewer_id=k,review_sha256=sha(v)) for k,v in reviews.items()])
    return pr,lr,authority,reviews


class RelationReviewTests(unittest.TestCase):
    def test_three_way_groups_balanced_and_deterministic(self):
        rows=[dict(premise=f'Premise {i}',hypothesis=f'Hypothesis {i} variant {j}',label=j) for i in range(60) for j in range(3)]
        rows += [dict(premise='Premise 0',hypothesis='Hypothesis 0 variant 0',label=1),dict(premise='Other',hypothesis='Unknown',label=-1)]
        parts,counts=select_groups(rows,{'premise 1'},limit=40)
        self.assertEqual((parts,counts),select_groups(rows,{'premise 1'},limit=40))
        self.assertEqual(counts['conflicting_pair_groups'],1);self.assertEqual(counts['protected_text_overlap'],3);self.assertEqual(counts['no_gold'],1)
        self.assertEqual(Counter(r['annotated_relation'] for part in parts.values() for r in part),{'entailment':40,'neutral':40,'contradiction':40})
        self.assertTrue(all(r['irrelevance'] is None and r['explicit_contradiction'] is None for part in parts.values() for r in part))

    def test_neutral_is_not_automatically_unrelated(self):
        self.assertEqual(validate_labels(labels())['irrelevance'],'no')
        with self.assertRaises(ValueError):validate_labels({**labels('contradiction'),'same_predicate':'unknown'})
        with self.assertRaises(ValueError):validate_labels({**labels('entailment'),'irrelevance':'yes'})
        with self.assertRaises(ValueError):validate_labels({**labels(),'polarity':'refute'})

    def test_binding_requires_trusted_authority_and_rights(self):
        pr,lr,a,rr=fixture();ar=encoded(a)
        good=audit_admission(pr,lr,ar,sha(ar),rr);self.assertEqual(good['counts'],{'agreement_for_development_review':2});self.assertFalse(good['training_artifact_exported']);self.assertFalse(good['promotion_eligible'])
        with self.assertRaises(ValueError):audit_admission(pr,lr,ar,'0'*64,rr)
        a['rights']['assin2']['local_training_allowed']=False;ar=encoded(a)
        with self.assertRaises(ValueError):audit_admission(pr,lr,ar,sha(ar),rr)

    def test_missing_exclusion_or_changed_review_fails(self):
        pr,lr,a,rr=fixture();a['exclusion_receipt']['registered_text_exclusion_passed']=False;ar=encoded(a)
        with self.assertRaises(ValueError):audit_admission(pr,lr,ar,sha(ar),rr)
        pr,lr,a,rr=fixture();rr['fixture_a']+=b' ';ar=encoded(a)
        with self.assertRaises(ValueError):audit_admission(pr,lr,ar,sha(ar),rr)

    def test_disagreement_quarantined_even_with_valid_pins(self):
        pr,lr,a,rr=fixture();data=read_json(rr['fixture_b']);data['rows'][0]['labels']=labels('contradiction');rr['fixture_b']=encoded(data);a['reviewers'][1]['review_sha256']=sha(rr['fixture_b']);ar=encoded(a)
        result=audit_admission(pr,lr,ar,sha(ar),rr);self.assertEqual(result['counts'],{'quarantined_disagreement':1,'agreement_for_development_review':1})

    def test_incomplete_and_duplicate_tasks_fail(self):
        pr,lr,a,rr=fixture();data=read_json(rr['fixture_a']);data['rows'].pop();rr['fixture_a']=encoded(data);a['reviewers'][0]['review_sha256']=sha(rr['fixture_a']);ar=encoded(a)
        with self.assertRaises(ValueError):audit_admission(pr,lr,ar,sha(ar),rr)
        with self.assertRaises(ValueError):read_json(b'{"schema":1,"schema":2}')


if __name__=='__main__':unittest.main()
