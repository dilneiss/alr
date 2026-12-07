#!/usr/bin/env python3
"""C61: blinded relation review packets and fail-closed admission audit.

Reviewers label the text, not source labels or split names. Trusted callers
must pin the approval document independently. Hashes bind records; they do
not authenticate people or prove independence, rights, or semantic truth.
This tool emits audit decisions only, never a trainable artifact or weights.
"""
import argparse
import collections
import json
import re
from pathlib import Path

from v9_9_3_build_natural_relation_corpus import fold, sha
from v9_9_3_reconstruct_kit_choice import fingerprint

FIELDS={
    'relation': {'entailment','contradiction','neutral','unknown'},
    'same_entity': {'yes','no','unknown'},
    'same_predicate': {'yes','no','unknown'},
    'polarity': {'support','refute','undetermined'},
    'information_state': {'observed','reported','hypothetical','conditional','historical','forecast','unconfirmed','unknown'},
    'explicit_contradiction': {'yes','no','unknown'},
    'irrelevance': {'yes','no','unknown'},
}


def require(condition,message):
    if not condition:raise ValueError(message)


def read_json(raw):
    def unique(pairs):
        out={}
        for k,v in pairs:
            require(k not in out,'Duplicate JSON key');out[k]=v
        return out
    def nonfinite(value):raise ValueError('Nonfinite JSON number '+value)
    return json.loads(raw,object_pairs_hook=unique,parse_constant=nonfinite)


def encoded(value):return (json.dumps(value,ensure_ascii=False,indent=2,sort_keys=True)+'\n').encode('utf8')


def is_digest(value):return isinstance(value,str) and re.fullmatch(r'[0-9a-f]{64}',value) is not None


def make_packets(c60,snli,source_pins):
    tasks=[];ledger={}
    selected={ident for q in c60['review_queue'] for ident in q['entailment_ids']+q['non_entailment_ids']}
    require(selected,'Missing C60 review queue')
    for source,payload in [('assin2',c60),('snli',snli)]:
        require(payload['development_only'] is True and payload['formal_qualification'] is False and payload['training_approved'] is False,'Unexpected source approval')
        for split,rows in payload['parts'].items():
            require(split in ('fit','holdout'),'Unknown partition')
            for r in rows:
                if source=='assin2' and r['id'] not in selected:continue
                text=dict(premise=r['premise'],hypothesis=r['hypothesis'],language=r['language']);text_hash=fingerprint(text)
                ident=fingerprint(['c61-review',source,source_pins[source],r['id'],text_hash])
                require(ident not in ledger,'Duplicate task')
                tasks.append(dict(task_id=ident,text_sha256=text_hash,**text))
                ledger[ident]=dict(source=source,source_id=r['id'],source_payload_sha256=source_pins[source],partition=split,family=r['family'],text_sha256=text_hash)
    require({r['source_id'] for r in ledger.values() if r['source']=='assin2'}==selected,'Review queue source mismatch')
    tasks.sort(key=lambda r:r['task_id'])
    # Verify isolation across sources and partitions, including both fields.
    text_parts=collections.defaultdict(set);family_parts=collections.defaultdict(set)
    for t in tasks:
        r=ledger[t['task_id']];key=(r['source'],r['partition'])
        for k in ('premise','hypothesis'):text_parts[fold(t[k])].add(key)
        family_parts[(r['source'],r['family'])].add(r['partition'])
    require(all(len(v)==1 for v in text_parts.values()) and all(len(v)==1 for v in family_parts.values()),'Cross-source or cross-partition overlap')
    packet=dict(schema=1,development_only=True,formal_qualification=False,fields={k:sorted(v) for k,v in FIELDS.items()},tasks=tasks)
    private_ledger=dict(schema=1,development_only=True,formal_qualification=False,packet_sha256=sha(encoded(packet)),source_pins=source_pins,rows=ledger)
    return packet,private_ledger


def validate_labels(labels):
    require(isinstance(labels,dict) and set(labels)==set(FIELDS),'Incomplete or extra review dimensions')
    require(all(isinstance(labels[k],str) and labels[k] in allowed for k,allowed in FIELDS.items()),'Invalid label value')
    l=labels;relation=l['relation'];pol=l['polarity'];explicit=l['explicit_contradiction'];irrelevant=l['irrelevance']
    # Three-way NLI is separate from explicit predicate-level contradiction.
    # Neutral can refer to the same entity and predicate without settling it.
    require(pol=={'entailment':'support','contradiction':'refute','neutral':'undetermined','unknown':'undetermined'}[relation],'Relation/polarity mismatch')
    if explicit=='yes':require(relation=='contradiction' and l['same_entity']=='yes' and l['same_predicate']=='yes' and l['information_state']=='observed' and irrelevant=='no','Unlicensed explicit contradiction')
    if irrelevant=='yes':require(relation in ('neutral','unknown') and pol=='undetermined' and explicit!='yes','Irrelevance cannot settle polarity')
    if relation in ('entailment','contradiction'):require(irrelevant!='yes','Decisive relation marked irrelevant')
    return l


def parse_review(raw,packet_sha,ledger,reviewer):
    data=read_json(raw)
    require(set(data)=={'schema','packet_sha256','reviewer_id','human_review_attested','rows'},'Invalid review envelope')
    require(type(data['schema']) is int and data['schema']==1 and data['packet_sha256']==packet_sha and data['reviewer_id']==reviewer and data['human_review_attested'] is True,'Review binding/attestation mismatch')
    result={}
    for r in data['rows']:
        require(set(r)=={'task_id','text_sha256','labels','rationale'},'Invalid review row')
        ident=r['task_id'];require(ident in ledger and ident not in result,'Unexpected or duplicate review task')
        require(r['text_sha256']==ledger[ident]['text_sha256'],'Stale review text')
        require(isinstance(r['rationale'],str) and 8<=len(r['rationale'].strip())<=2048,'Missing or oversized rationale')
        result[ident]=validate_labels(r['labels'])
    require(set(result)==set(ledger),'Incomplete reviewer inventory')
    return result


def audit_admission(packet_raw,ledger_raw,authority_raw,authority_pin,review_blobs):
    """All inputs are pinned by a caller-controlled approval envelope.

    No self-issued approval envelope is created by this module. No inference
    of identity or review independence from a different string alone.
    """
    require(is_digest(authority_pin) and sha(authority_raw)==authority_pin,'Untrusted authority envelope')
    a=read_json(authority_raw);ledger=read_json(ledger_raw);packet=read_json(packet_raw)
    require(set(a)=={'schema','packet_sha256','ledger_sha256','independence_attestation_sha256','exclusion_receipt','rights','reviewers'},'Invalid authority schema')
    require(type(a['schema']) is int and a['schema']==1 and a['packet_sha256']==sha(packet_raw) and a['ledger_sha256']==sha(ledger_raw) and ledger['packet_sha256']==sha(packet_raw),'Packet/ledger binding mismatch')
    require(is_digest(a['independence_attestation_sha256']),'Missing independent attestation reference')
    rows=ledger['rows'];tasks=packet['tasks'];task_ids=set()
    require(packet['development_only'] is True and packet['formal_qualification'] is False and ledger['development_only'] is True and ledger['formal_qualification'] is False,'Invalid development scope')
    for t in tasks:
        ident=t['task_id'];require(ident in rows and ident not in task_ids,'Invalid task inventory');task_ids.add(ident)
        require(t['text_sha256']==rows[ident]['text_sha256']==fingerprint({k:t[k] for k in ('premise','hypothesis','language')}),'Task content mismatch')
    require(task_ids==set(rows),'Ledger inventory mismatch')
    x=a['exclusion_receipt'];require(set(x)=={'packet_sha256','registry_sha256','receipt_sha256','registered_text_exclusion_passed'} and x['packet_sha256']==sha(packet_raw) and is_digest(x['registry_sha256']) and is_digest(x['receipt_sha256']) and x['registered_text_exclusion_passed'] is True,'Independent registered-text exclusion not established')
    require(set(a['rights'])==set(ledger['source_pins']),'Rights source inventory mismatch')
    for s,r in a['rights'].items():
        require(set(r)=={'source_payload_sha256','approval_document_sha256','local_training_allowed'} and r['source_payload_sha256']==ledger['source_pins'][s] and is_digest(r['approval_document_sha256']) and r['local_training_allowed'] is True,'Missing source-specific training approval')
    reviewers=a['reviewers'];require(isinstance(reviewers,list) and len(reviewers)==2,'Exactly two trusted review references required')
    require(all(set(r)=={'reviewer_id','review_sha256'} and isinstance(r['reviewer_id'],str) and bool(r['reviewer_id'].strip()) and is_digest(r['review_sha256']) for r in reviewers),'Invalid reviewer reference')
    ids=[r['reviewer_id'] for r in reviewers];require(len(set(ids))==2 and set(review_blobs)==set(ids),'Reviewer identity or inventory collision')
    reviews=[]
    for r in reviewers:
        raw=review_blobs[r['reviewer_id']];require(sha(raw)==r['review_sha256'],'Review digest mismatch');reviews.append(parse_review(raw,sha(packet_raw),rows,r['reviewer_id']))
    outcomes={};counts=collections.Counter();by_source=collections.defaultdict(collections.Counter)
    for ident,row in sorted(rows.items()):
        left,right=(v[ident] for v in reviews)
        if left!=right:decision='quarantined_disagreement'
        elif left['relation']=='unknown' or left['information_state']!='observed':decision='quarantined_unresolved_or_nonobserved'
        else:decision='agreement_for_development_review'
        counts[decision]+=1;by_source[row['source']][decision]+=1
        outcomes[ident]=dict(decision=decision,source=row['source'],partition=row['partition'],agreed_labels=left if left==right else None)
    return dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_artifact_exported=False,authority_sha256=authority_pin,packet_sha256=sha(packet_raw),ledger_sha256=sha(ledger_raw),counts=dict(counts),by_source={k:dict(v) for k,v in by_source.items()},outcomes=outcomes,limitations=['An out-of-band trusted pin is required; referenced attestations and legal/exclusion receipts are not independently authenticated by this script.','Agreement is not truth or production qualification. This audit cannot grant training or redistribution rights and emits no model-ready corpus.'])


def main():
    p=argparse.ArgumentParser(description=__doc__);sub=p.add_subparsers(dest='command',required=True)
    b=sub.add_parser('prepare');b.add_argument('--audit',type=Path,required=True)
    v=sub.add_parser('validate');v.add_argument('--authority',type=Path,required=True);v.add_argument('--authority-sha256',required=True);v.add_argument('--review-a',type=Path,required=True);v.add_argument('--review-b',type=Path,required=True);v.add_argument('--audit',type=Path,required=True)
    a=p.parse_args();root=Path(__file__).resolve().parents[1];local=root/'data/datasets/dev_export/snli';packet=local/'c61-blind-review.json';ledger=local/'c61-private-ledger.json'
    require(not a.audit.exists(),'Refuse audit overwrite')
    if a.command=='prepare':
        require(not packet.exists() and not ledger.exists(),'Refuse packet overwrite')
        sources={'assin2':root/'data/datasets/dev_export/assin2/c60-relation-corpus.json','snli':local/'c61-corpus.json'}
        manifests={'assin2':root/'data/audit/v9/v9.9.3/natural-relation-corpus-c60.json','snli':root/'data/audit/v9/v9.9.3/snli-import-c61.json'}
        raw={k:f.read_bytes() for k,f in sources.items()};pins={k:sha(v) for k,v in raw.items()}
        require(all(read_json(manifests[k].read_bytes())['local_payload_sha256']==v for k,v in pins.items()),'Source audit mismatch')
        tasks,records=make_packets(read_json(raw['assin2']),read_json(raw['snli']),pins)
        with packet.open('xb') as f:f.write(encoded(tasks))
        with ledger.open('xb') as f:f.write(encoded(records))
        counts=collections.Counter((r['source'],r['partition']) for r in records['rows'].values())
        report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_approved=False,packet_sha256=sha(packet.read_bytes()),ledger_sha256=sha(ledger.read_bytes()),source_pins=pins,source_partition_counts={s:{part:counts[(s,part)] for part in ('fit','holdout')} for s in pins},tasks=len(tasks['tasks']),independently_reviewed=0,authority_status='missing',rights_status='pending_project_approval',exclusion_status='pending_independent_receipt',builder_sha256=sha(Path(__file__).read_bytes()))
    else:
        raw=a.authority.read_bytes();require(sha(raw)==a.authority_sha256,'Untrusted authority envelope')
        refs=read_json(raw)['reviewers'];require(len(refs)==2,'Invalid reviewer inventory')
        report=audit_admission(packet.read_bytes(),ledger.read_bytes(),raw,a.authority_sha256,{refs[0]['reviewer_id']:a.review_a.read_bytes(),refs[1]['reviewer_id']:a.review_b.read_bytes()})
    with a.audit.open('xb') as f:f.write(encoded(report))
    print(json.dumps({k:v for k,v in report.items() if k!='outcomes'},indent=2))


if __name__=='__main__':main()
