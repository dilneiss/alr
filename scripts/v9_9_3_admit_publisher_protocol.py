#!/usr/bin/env python3
"""Validate externally pinned C64 source approval and exclusion evidence.

No self-issued approval, no training, no source text export. The supplied
authority pin must be obtained out of band. This cannot authenticate a person
or establish the legal sufficiency of a document.
"""
import argparse
import json
from pathlib import Path

from v9_9_3_prepare_publisher_protocol import (LOCAL,AUDIT,ROOT,prepare,registry_pins,PARTITIONS)
from v9_9_3_relation_review_contract import encoded,is_digest,read_json,require,sha


def admit(payload_raw,audit_raw,protocol_raw,request_raw,local_audit_raw,authority_raw,authority_pin,rights_raw,receipt_raw,pins):
    require(is_digest(authority_pin) and sha(authority_raw)==authority_pin,'Untrusted external authority')
    protocol,request,summary=prepare(payload_raw,audit_raw,pins)
    require(encoded(protocol)==protocol_raw and encoded(request)==request_raw,'Frozen protocol or registry mismatch')
    local=read_json(local_audit_raw)
    require(local['protocol_sha256']==sha(protocol_raw) and local['exclusion_request_sha256']==sha(request_raw) and local['registry_sha256']==request['registry_sha256'],'Local diagnostic binding mismatch')
    screen=local['local_screen']
    require(screen['request_sha256']==sha(request_raw) and screen['local_exact_screen_zero_overlap'] is True and screen['unique_matching_candidate_keys']==0 and set(screen['files'])==set(pins),'Local screen missing or overlapping')
    require(all(screen['files'][p]['source_sha256']==v and screen['files'][p]['matching_candidate_keys']==0 for p,v in pins.items()),'Local file screen mismatch')
    a=read_json(authority_raw)
    require(set(a)=={'schema','scope','payload_sha256','source_audit_sha256','protocol_sha256','exclusion_request_sha256','local_audit_sha256','rights_document_sha256','exclusion_receipt_sha256','local_training_allowed'},'Invalid authority envelope')
    require(type(a['schema']) is int and a['schema']==1 and a['scope']=='publisher_nli_c64_development_only' and a['local_training_allowed'] is True,'Local training not authorized')
    for key,raw in [('payload_sha256',payload_raw),('source_audit_sha256',audit_raw),('protocol_sha256',protocol_raw),('exclusion_request_sha256',request_raw),('local_audit_sha256',local_audit_raw),('rights_document_sha256',rights_raw),('exclusion_receipt_sha256',receipt_raw)]:
        require(a[key]==sha(raw),'Authority document binding mismatch: '+key)
    require(bool(rights_raw.strip()),'Missing source rights document')
    r=read_json(receipt_raw)
    require(set(r)=={'schema','scope','request_sha256','payload_sha256','protocol_sha256','registry_sha256','custodian_id','independence_attestation_sha256','registered_text_exclusion_passed','files'},'Invalid receipt envelope')
    require(type(r['schema']) is int and r['schema']==1 and r['scope']=='independent_registered_text_exclusion' and r['registered_text_exclusion_passed'] is True,'Independent exclusion not established')
    require(r['request_sha256']==sha(request_raw) and r['payload_sha256']==sha(payload_raw) and r['protocol_sha256']==sha(protocol_raw) and r['registry_sha256']==request['registry_sha256'],'Receipt binding mismatch')
    require(isinstance(r['custodian_id'],str) and bool(r['custodian_id'].strip()) and is_digest(r['independence_attestation_sha256']),'Missing custodian reference')
    require(set(r['files'])==set(pins),'Incomplete or extra registry file inventory')
    for path,digest in pins.items():
        f=r['files'][path]
        require(set(f)=={'source_sha256','coverage_attested','matching_candidate_keys'} and f['source_sha256']==digest and f['coverage_attested'] is True and type(f['matching_candidate_keys']) is int and f['matching_candidate_keys']==0,'Incomplete or overlapping receipt: '+path)
    return dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_artifact_exported=False,external_authority_sha256=authority_pin,exclusion_receipt_sha256=sha(receipt_raw),protocol_sha256=sha(protocol_raw),registry_sha256=request['registry_sha256'],partitions=summary,auxiliary_supervision='all_masked',document_bindings_verified=True,limitations=['External pin and custodian attestations are trust inputs, not authenticated by this script. Independent approval must actually be obtained; fixture attestations are never real approvals.','This validates the document contract only. A trainer must consume the exact frozen protocol; no training or model export is performed here.'])


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('authority','rights','receipt','output'):p.add_argument('--'+n,type=Path,required=True)
    p.add_argument('--authority-sha256',required=True);a=p.parse_args();require(not a.output.exists(),'Refuse overwrite')
    # Verify external approval before loading local corpus or registry.
    raw=a.authority.read_bytes();require(is_digest(a.authority_sha256) and sha(raw)==a.authority_sha256,'Untrusted external authority')
    result=admit((LOCAL/'c61-corpus.json').read_bytes(),(AUDIT/'snli-import-c61.json').read_bytes(),(LOCAL/'c64-publisher-protocol.json').read_bytes(),(LOCAL/'c64-exclusion-request.json').read_bytes(),(AUDIT/'publisher-protocol-c64.json').read_bytes(),raw,a.authority_sha256,a.rights.read_bytes(),a.receipt.read_bytes(),registry_pins(ROOT))
    with a.output.open('xb') as f:f.write(encoded(result))
    print(json.dumps(result,indent=2))


if __name__=='__main__':main()
