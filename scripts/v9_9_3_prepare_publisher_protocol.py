#!/usr/bin/env python3
"""C64: freeze natural-NLI partitions and a blinded exclusion request.

Preparation does not read registered evaluation contents or train weights.
The optional local screen is an aggregate-only diagnostic, not an independent
receipt. A custodian must establish coverage and approve the actual source.
"""
import argparse
import collections
import json
from pathlib import Path

from v9_9_3_build_evidence import GATE_DATASETS
from v9_9_3_build_natural_relation_corpus import fold, sha
from v9_9_3_relation_review_contract import encoded, is_digest, read_json, require
from v9_9_3_reconstruct_kit_choice import fingerprint

ROOT=Path(__file__).resolve().parents[1]
LOCAL=ROOT/'data/datasets/dev_export/snli'
AUDIT=ROOT/'data/audit/v9/v9.9.3'
LABELS={'entailment','neutral','contradiction'}
PARTITIONS=('fit','selection','holdout')
NORMALIZATION='c60-nfkd-casefold-word-space-v1'


def text_key(s):
    return sha(fold(s).encode('utf8'))


def load_source(payload_raw,audit_raw):
    p=read_json(payload_raw);a=read_json(audit_raw)
    require(p['development_only'] is True and p['formal_qualification'] is False and p['training_approved'] is False and a['training_approved'] is False,'Unexpected source scope')
    require(a['local_payload_sha256']==sha(payload_raw) and p['source_file_sha256']==a['source_sha256'] and p['source_manifest_sha256']==a['source_manifest_sha256'],'Source binding mismatch')
    require(set(p['parts'])=={'fit','holdout'},'Unexpected source partitions')
    for part,rows in p['parts'].items():
        require(fingerprint(rows)==a['partitions'][part]['inventory_sha256'],'Source partition changed')
    return p


def split_components(source):
    parts={s:[] for s in PARTITIONS}
    # Preserve C61 holdout exactly. Split the fit pool by predeclared family
    # digest only, without reading prediction or performance information.
    for r in source['parts']['fit']:
        f=r['family'];require(is_digest(f),'Invalid family ID')
        dest='selection' if int(fingerprint(['c64-selection',f])[:8],16)%5==0 else 'fit'
        parts[dest].append(r)
    parts['holdout']=list(source['parts']['holdout'])
    rows=[r for part in parts.values() for r in part]
    require(all(parts.values()) and len({r['id'] for r in rows})==len(rows),'Empty or duplicate inventory')
    family_parts=collections.defaultdict(set);text_parts=collections.defaultdict(set);group_parts=collections.defaultdict(set);groups=collections.defaultdict(list)
    for s,rr in parts.items():
        for r in rr:
            require(is_digest(r['family']) and is_digest(r['group']) and r['annotated_relation'] in LABELS,'Invalid source row')
            require(all(r[k] is None for k in ('same_entity','same_predicate','explicit_contradiction','irrelevance','information_state')) and r['independently_reviewed'] is False,'Unlicensed auxiliary supervision')
            family_parts[r['family']].add(s);group_parts[r['group']].add(s);groups[r['group']].append(r)
            for k in ('premise','hypothesis'):
                require(bool(fold(r[k])),'Empty normalized text');text_parts[text_key(r[k])].add(s)
    require(all(len(v)==1 for d in (family_parts,text_parts,group_parts) for v in d.values()),'Cross-partition component/text/group leakage')
    for rr in groups.values():
        require(len(rr)==3 and {r['annotated_relation'] for r in rr}==LABELS and len({text_key(r['premise']) for r in rr})==1 and len({r['family'] for r in rr})==1,'Incomplete three-way premise group')
    return parts


def registry_paths(root):
    # Registered gate dataset files plus the Decisions request inputs. The
    # published gate map includes manifests and descriptions as conservative
    # exclusion sources; no claim is made about unavailable sealed corpora.
    paths={p for ps in GATE_DATASETS.values() for p in ps}
    for v in ('v9_9','v9_9_1'):
        base=root/'data/eval/decisions'/v
        requests=sorted((base/'requests').glob('*.json'))
        require(requests,'Missing Decisions request inventory: '+v)
        paths.update(p.relative_to(root).as_posix() for p in requests)
    return sorted(paths)


def registry_pins(root):
    return {p:sha((root/p).read_bytes()) for p in registry_paths(root)}


def prepare(payload_raw,audit_raw,pins):
    p=load_source(payload_raw,audit_raw);parts=split_components(p)
    require(pins and all(is_digest(x) for x in pins.values()),'Invalid registry inventory')
    # No source text, source labels, or registered data in the request.
    keys={text_key(r[k]) for rr in parts.values() for r in rr for k in ('premise','hypothesis')}
    protocol=dict(schema=1,development_only=True,formal_qualification=False,training_approved=False,source_payload_sha256=sha(payload_raw),source_audit_sha256=sha(audit_raw),normalization=NORMALIZATION,parts={s:[r['id'] for r in rr] for s,rr in parts.items()},partition_sha256={s:fingerprint(rr) for s,rr in parts.items()},selection_rule='sha256(c64-selection,family) first 32 bits mod 5 == 0',group_unit='publisher_three_way_same_premise',auxiliary_supervision='all_masked',selection_contract=dict(max_individual_regressions=0,max_new_neutral_decisive=0,max_lost_complete_groups=0,min_recovered=1,min_gained_complete_groups=1),holdout_preserved=True)
    request=dict(schema=1,development_only=True,formal_qualification=False,protocol_sha256=sha(encoded(protocol)),payload_sha256=sha(payload_raw),normalization=NORMALIZATION,candidate_text_keys=sorted(keys),registered_files=pins,registry_sha256=fingerprint(pins),receipt_status='requested_not_independently_verified')
    summary={s:dict(rows=len(rr),families=len({r['family'] for r in rr}),groups=len({r['group'] for r in rr}),labels=dict(collections.Counter(r['annotated_relation'] for r in rr))) for s,rr in parts.items()}
    return protocol,request,summary


def string_leaves(obj):
    if isinstance(obj,str):yield obj
    elif isinstance(obj,list):
        for v in obj:yield from string_leaves(v)
    elif isinstance(obj,dict):
        for v in obj.values():yield from string_leaves(v)


def screen(request,read_file):
    require(request['normalization']==NORMALIZATION and request['receipt_status']=='requested_not_independently_verified','Invalid request scope')
    keys=set(request['candidate_text_keys']);pins=request['registered_files']
    require(keys and len(keys)==len(request['candidate_text_keys']) and all(is_digest(x) for x in keys) and fingerprint(pins)==request['registry_sha256'],'Invalid exclusion request')
    results={};matched=set()
    for path,digest in sorted(pins.items()):
        raw=read_file(path);require(sha(raw)==digest,'Registry file changed: '+path)
        if path.endswith('.jsonl'):objects=[read_json(line) for line in raw.splitlines() if line.strip()]
        else:objects=[read_json(raw)]
        strings={text_key(v) for obj in objects for v in string_leaves(obj) if fold(v)}
        hits=strings&keys;matched.update(hits)
        results[path]=dict(unique_string_keys=len(strings),matching_candidate_keys=len(hits),source_sha256=digest)
    # Do not return matching keys, protected text, labels or record IDs. A
    # collision blocks the current corpus; do not tune/remove rows from it.
    return dict(development_only=True,formal_qualification=False,independent=False,training_approved=False,registered_text_exclusion_passed=False,local_exact_screen_zero_overlap=not matched,unique_matching_candidate_keys=len(matched),files=results,request_sha256=sha(encoded(request)),limitations=['All string values in the pinned local JSON/JSONL files are conservatively hashed, including metadata; exact normalized string match only. No substring, semantic paraphrase, image-family or sealed corpus guarantee.','This is a same-agent local screen; it cannot issue an independent exclusion receipt. A match blocks this corpus and is not used to optimize it.','No protected text, labels, matching hashes or record IDs are emitted.'] )


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--audit',type=Path,required=True);args=parser.parse_args()
    protocol_path=LOCAL/'c64-publisher-protocol.json';request_path=LOCAL/'c64-exclusion-request.json'
    require(not any(f.exists() for f in (protocol_path,request_path,args.audit)),'Refuse overwrite')
    payload=(LOCAL/'c61-corpus.json').read_bytes();source_audit=(AUDIT/'snli-import-c61.json').read_bytes();pins=registry_pins(ROOT)
    protocol,request,summary=prepare(payload,source_audit,pins)
    # Same-agent diagnostic is strictly separated from training. Only counts
    # enter this report; no evaluation text enters the preparation or fitter.
    local_screen=screen(request,lambda p:(ROOT/p).read_bytes())
    require(registry_pins(ROOT)==pins and (LOCAL/'c61-corpus.json').read_bytes()==payload and (AUDIT/'snli-import-c61.json').read_bytes()==source_audit,'Inputs changed')
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_approved=False,external_corpus_trained=False,source_payload_sha256=sha(payload),source_audit_sha256=sha(source_audit),protocol_sha256=sha(encoded(protocol)),exclusion_request_sha256=sha(encoded(request)),registry_sha256=request['registry_sha256'],registered_files=len(pins),candidate_text_keys=len(request['candidate_text_keys']),partitions=summary,local_screen=local_screen,independent_receipt_status='missing',rights_status='pending_project_approval',builder_sha256=sha(Path(__file__).read_bytes()))
    for path,data in ((protocol_path,protocol),(request_path,request),(args.audit,report)):
        with path.open('xb') as f:f.write(encoded(data))
    print(json.dumps({k:v for k,v in report.items() if k!='local_screen'},indent=2));print('Local screen:',local_screen['local_exact_screen_zero_overlap'],local_screen['unique_matching_candidate_keys'])


if __name__=='__main__':main()
