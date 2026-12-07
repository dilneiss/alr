#!/usr/bin/env python3
"""C60: source-verified natural relation inventory and adjudication queue.

Read upstream TRAIN only. Development calibration/validation are exclusion
inputs (text and ID only); no final test or qualification labels are read.
ASSIN2 None means not annotated entailment, NOT proven contradiction or
unrelatedness. Keep source text local: the repository's license manifest is
unspecified. Public audit output contains digests and counts, not text.
"""
import argparse
import collections
import hashlib
import json
import math
import re
import unicodedata
import xml.etree.ElementTree as ET
from pathlib import Path

from v9_9_3_reconstruct_kit_choice import fingerprint

ASSIN_SOURCES = {'assin2_tr', 'assin2_tr_full'}
UPSTREAM_LABELS = {'Entailment': 'entailment', 'None': 'none'}
REVIEW_DIMENSIONS = ['same_entity', 'same_predicate', 'polarity', 'information_state', 'explicit_contradiction', 'irrelevance']


def sha(b):
    return hashlib.sha256(b).hexdigest()


def fold(text):
    """Conservative exclusion key, not a semantic equivalence relation."""
    s = ''.join(c for c in unicodedata.normalize('NFKD', text.casefold()) if not unicodedata.combining(c))
    return re.sub(r'[^\w]+', ' ', s).strip()


def exact(text):
    return unicodedata.normalize('NFC', text).strip()


def pair(row):
    return exact(row['premise']), exact(row['hypothesis'])


def read_jsonl(raw):
    return [json.loads(line) for line in raw.decode('utf8').splitlines() if line.strip()]


def parse_upstream(raw, manifest):
    if manifest['dataset_id'] != 'assin2' or set(manifest['label_mapping']['original_labels']) != set(UPSTREAM_LABELS):
        raise ValueError('Unexpected dataset or label contract')
    pins = [x for x in manifest['files'] if x['path'] == 'train.xml']
    if len(pins) != 1 or pins[0]['sha256'] != sha(raw) or pins[0]['bytes'] != len(raw):
        raise ValueError('Upstream TRAIN integrity mismatch')
    if b'<!DOCTYPE' in raw.upper() or b'<!ENTITY' in raw.upper():
        raise ValueError('XML declarations not allowed')
    root = ET.fromstring(raw)
    if root.tag != 'entailment-corpus':
        raise ValueError('Unexpected XML root')
    result = {}
    for x in root.findall('pair'):
        ident = 'assin2_tr_' + x.attrib['id']
        if ident in result or x.attrib['entailment'] not in UPSTREAM_LABELS:
            raise ValueError('Invalid upstream ID or label')
        score = float(x.attrib['similarity'])
        if not math.isfinite(score) or not 1 <= score <= 5:
            raise ValueError('Invalid similarity')
        result[ident] = dict(id=ident, premise=exact(x.findtext('t')), hypothesis=exact(x.findtext('h')), entailment=UPSTREAM_LABELS[x.attrib['entailment']], similarity=score)
    if len(result) != manifest['sample_counts']['upstream_train']:
        raise ValueError('Incomplete upstream TRAIN')
    return result


def verify_export(train, calibration, validation, upstream):
    # No calibration/validation labels enter this function's decisions.
    ids = [r['id'] for r in train+calibration+validation]
    if len(ids) != len(set(ids)):
        raise ValueError('Duplicate or cross-partition export ID')
    if {r['id'] for r in train+calibration} != set(upstream):
        raise ValueError('TRAIN/calibration ID partition does not exhaust upstream TRAIN')
    for r in train:
        u = upstream[r['id']]
        if pair(r) != pair(u) or r['entailment'] != u['entailment'] or float(r['similarity']) != u['similarity']:
            raise ValueError('Development TRAIN differs from pinned original: '+r['id'])
    for r in calibration:
        if pair(r) != pair(upstream[r['id']]):
            raise ValueError('Calibration text mismatch')
    return {fold(r[k]) for r in calibration+validation for k in ('premise','hypothesis')}


def audit_cache(rows, train):
    upstream_pairs = collections.defaultdict(set)
    for r in train:
        upstream_pairs[pair(r)].add(r['entailment'])
    counts = collections.defaultdict(collections.Counter)
    dispositions = []
    for i,r in enumerate(rows):
        source = r.get('source', 'unknown')
        gold = r.get('gold_relation')
        if source in ASSIN_SOURCES:
            labels = upstream_pairs[(exact(r['state']),exact(r['proposition']))]
            expected = {'ENTAILMENT':'entailment','NEUTRAL':'none'}.get(gold)
            disposition = 'verified_binary_source' if expected is not None and labels == {expected} else 'quarantined_source_or_label_mismatch'
        elif source in {'paraphrase_noul','compositional_noul','v93_tr','v96_op_curated_ent','v96_op_curated_con','v96_op_curated_neu'}:
            disposition = 'quarantined_authored_relation_review'
        elif source == 'kit_jev_dev_noul':
            disposition = 'quarantined_task_boolean_not_nli'
        elif source.startswith('v96_score_'):
            disposition = 'quarantined_rubric_not_nli'
        elif source.startswith(('v96_pool_','v96_desc_','v96_dec_flip_')):
            disposition = 'quarantined_derived_or_pseudo_relation'
        else:
            disposition = 'quarantined_unverified_provenance'
        counts[source][disposition] += 1
        dispositions.append(dict(index=i,source=source,cached_label=gold,pair_sha256=fingerprint([r.get('state'),r.get('proposition')]),disposition=disposition))
    return {k:dict(v) for k,v in sorted(counts.items())},dispositions


def partition(train, protected):
    counts = collections.Counter(); grouped = collections.defaultdict(list)
    for r in train:
        keys = tuple(fold(x) for x in pair(r))
        if not all(keys):
            counts['empty_normalized'] += 1; continue
        if protected.intersection(keys):
            counts['protected_text_overlap'] += 1; continue
        grouped[keys].append(r)
    clean=[]
    for key,rows in sorted(grouped.items()):
        if len({r['entailment'] for r in rows}) != 1:
            counts['conflicting_normalized_label_rows'] += len(rows); continue
        rows=sorted(rows,key=lambda r:r['id']);counts['duplicate_normalized_pair_rows']+=len(rows)-1
        # Keep every original ID for audit, without treating duplicates as
        # independent learning observations.
        clean.append((key,rows[0],[r['id'] for r in rows]))
    parent={}
    def root(x):
        parent.setdefault(x,x)
        while parent[x]!=x:
            parent[x]=parent[parent[x]];x=parent[x]
        return x
    for (a,b),_,_ in clean:
        x,y=root(a),root(b)
        if x!=y:parent[max(x,y)]=min(x,y)
    components=collections.defaultdict(list)
    for (a,_),r,ids in clean:components[root(a)].append((r,ids))
    parts={'fit':[],'holdout':[]}
    for family,rows in sorted(components.items()):
        family_id=fingerprint(['c60-connected-text',family]);split='holdout' if int(family_id[:8],16)%5==0 else 'fit'
        for r,ids in rows:
            label=r['entailment'];parts[split].append(dict(id=r['id'],upstream_ids=ids,family=family_id,source='assin2_upstream_train',language='pt-BR',premise=r['premise'],hypothesis=r['hypothesis'],annotated_binary_relation=label,similarity=r['similarity'],entailment_target=1 if label=='entailment' else 0,three_way_relation='entailment' if label=='entailment' else None,explicit_contradiction=None,irrelevance=None,independently_reviewed=False))
    a,b=({fold(r[k]) for r in parts[s] for k in ('premise','hypothesis')} for s in ('fit','holdout'))
    if a&b or (a|b)&protected or not all(parts.values()):raise ValueError('Partition isolation failed')
    counts['accepted_unique_rows']=sum(map(len,parts.values()));counts['components']=len(components)
    if sum(counts[k] for k in ('empty_normalized','protected_text_overlap','conflicting_normalized_label_rows','duplicate_normalized_pair_rows','accepted_unique_rows')) != len(train):raise ValueError('Row accounting mismatch')
    return parts,dict(counts)


def review_queue(parts):
    queue=[]
    for split,rows in parts.items():
        # Same normalized premise, mixed upstream binary annotations. The
        # relation between the two hypotheses is NOT implied by their labels.
        groups=collections.defaultdict(list)
        for r in rows:groups[fold(r['premise'])].append(r)
        for premise,items in sorted(groups.items()):
            positives=[r for r in items if r['annotated_binary_relation']=='entailment']
            unknown=[r for r in items if r['annotated_binary_relation']=='none']
            if not positives or not unknown:continue
            queue.append(dict(group_id=fingerprint([split,premise]),partition=split,family=items[0]['family'],entailment_ids=sorted(r['id'] for r in positives),non_entailment_ids=sorted(r['id'] for r in unknown),status='pending_independent_review',review_dimensions=REVIEW_DIMENSIONS,relation_labels=None))
    return queue


def build(bundle, upstream, manifest, train, calibration, validation):
    protected=verify_export(train,calibration,validation,upstream)
    sources,cache_rows=audit_cache(bundle['noul_train'],train)
    parts,counts=partition(train,protected);queue=review_queue(parts)
    # Local payload is intentionally not qualified for release or new weight
    # training until dataset-use terms and provenance are approved.
    payload=dict(schema=1,development_only=True,formal_qualification=False,redistribution_allowed=False,training_approved=False,license_status='unspecified_in_local_manifest',parts=parts,review_queue=queue)
    report=dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,training_approved=False,redistribution_allowed=False,source_manifest_license=manifest['license'],source_revision=manifest['revision'],source_attribution=manifest['attribution'],export_counts=dict(train=len(train),calibration=len(calibration),validation=len(validation),upstream_train=len(upstream)),protected_text_keys=len(protected),cache_rows=len(cache_rows),cache_by_source=sources,cache_dispositions=cache_rows,partition_counts=counts,partitions={s:dict(rows=len(rr),binary_labels=dict(collections.Counter(r['annotated_binary_relation'] for r in rr)),families=len({r['family'] for r in rr}),inventory_sha256=fingerprint(rr)) for s,rr in parts.items()},review_queue_counts=dict(collections.Counter(r['partition'] for r in queue)),review_queue_sha256=fingerprint(queue),payload_inventory_sha256=fingerprint(payload),limitations=['Local source manifest does not establish redistribution or commercial-use rights; payload is restricted to ignored local development storage. No weights fitted in C60.','ASSIN2 has binary entailment annotation only. None is not an explicit contradiction, neutral-only or unrelated label. Review candidates have no new relation labels.','Connected normalized-text components and local calibration/validation exclusion do not prove semantic family or paraphrase independence. Frozen model may have seen these development texts.','No final-test or registered evaluation data read. Cross-suite exclusion and independent D06/D07 review remain pending.'])
    return payload,report


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('bundle','manifest','upstream-train','train','calibration','validation','local-payload','audit'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args();root=Path(__file__).resolve().parents[1];allowed=(root/'data/datasets/dev_export/assin2').resolve()
    if a.local_payload.resolve().parent!=allowed or a.local_payload.suffix!='.json' or a.audit.exists() or a.local_payload.exists():raise ValueError('Payload must be new and inside local ignored ASSIN2 development storage')
    # The manifest is pinned to the original training file. Never accept a
    # generic raw XML path that could silently substitute test.xml.
    if a.upstream_train.resolve()!=(root/'data/datasets/raw/assin2/train.xml').resolve() or any(getattr(a,s).resolve()!=(allowed/(s+'.jsonl')).resolve() for s in ('train','calibration','validation')):raise ValueError('Unexpected source partition paths')
    raw={n:getattr(a,n).read_bytes() for n in ('bundle','manifest','upstream_train','train','calibration','validation')};manifest=json.loads(raw['manifest']);upstream=parse_upstream(raw['upstream_train'],manifest)
    payload,report=build(json.loads(raw['bundle']),upstream,manifest,*(read_jsonl(raw[s]) for s in ('train','calibration','validation')))
    if any(sha(getattr(a,n).read_bytes())!=sha(b) for n,b in raw.items()):raise ValueError('Inputs changed')
    encoded=(json.dumps(payload,ensure_ascii=False,sort_keys=True,indent=2)+'\n').encode('utf8')
    with a.local_payload.open('xb') as f:f.write(encoded)
    report.update(input_sha256={n:sha(b) for n,b in raw.items()},builder_sha256=sha(Path(__file__).read_bytes()),local_payload_sha256=sha(encoded),local_payload_path=a.local_payload.resolve().relative_to(root).as_posix())
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,ensure_ascii=False,sort_keys=True,indent=2);f.write('\n')
    print(json.dumps({k:report[k] for k in ('export_counts','partition_counts','partitions','review_queue_counts')},indent=2))


if __name__=='__main__':main()
