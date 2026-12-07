#!/usr/bin/env python3
"""C61: deterministic TRAIN-only three-way NLI import, never an activation.

Select balanced same-premise contrast groups from the pinned parquet. Source
text remains local. No validation/test access or inference of irrelevance.
"""
import argparse
import collections
import json
from pathlib import Path

from v9_9_3_build_natural_relation_corpus import fold, sha, read_jsonl
from v9_9_3_reconstruct_kit_choice import fingerprint

LABELS = ('entailment', 'neutral', 'contradiction')
GROUP_LIMIT = 1200


def select_groups(rows, protected, limit=GROUP_LIMIT):
    counts=collections.Counter(); groups={}
    # Store a normalized pair once; conflicting annotated labels quarantine
    # the pair instead of arbitrarily choosing a preferred class.
    pairs={}; conflicts=set()
    for ordinal, row in enumerate(rows):
        counts['source_rows']+=1
        label=row['label']
        if type(label) is not int or label not in (-1,0,1,2):raise ValueError('Unexpected label')
        if label==-1:counts['no_gold']+=1;continue
        p,h=row['premise'],row['hypothesis']
        if not isinstance(p,str) or not isinstance(h,str) or len(p)>512 or len(h)>512:
            counts['invalid_or_oversize']+=1;continue
        a,b=fold(p),fold(h)
        if not a or not b:counts['invalid_or_oversize']+=1;continue
        if {a,b}&protected:counts['protected_text_overlap']+=1;continue
        key=(a,b)
        if key in pairs:
            counts['duplicate_pair_rows']+=1
            if pairs[key][0]!=label:conflicts.add(key)
            continue
        pairs[key]=(label,ordinal,p,h)
    counts['conflicting_pair_groups']=len(conflicts)
    for (a,b),(label,ordinal,p,h) in pairs.items():
        if (a,b) in conflicts:continue
        key=fingerprint([a,b,ordinal]);group=groups.setdefault(a,{})
        if label not in group or key<group[label][0]:group[label]=(key,ordinal,p,h)
    counts['complete_three_way_premises']=sum(set(g)=={0,1,2} for g in groups.values())
    selected=sorted((a for a,g in groups.items() if set(g)=={0,1,2}),key=lambda a:(fingerprint(['c61-sample',a]),a))[:limit]
    if not selected:raise ValueError('No complete three-way premises')
    parent={}
    def root(x):
        parent.setdefault(x,x)
        while parent[x]!=x:parent[x]=parent[parent[x]];x=parent[x]
        return x
    for a in selected:
        for _,_,p,h in groups[a].values():
            x,y=root(a),root(fold(h))
            if x!=y:parent[max(x,y)]=min(x,y)
    parts={'fit':[],'holdout':[]}
    for a in selected:
        family=fingerprint(['c61-component',root(a)]);split='holdout' if int(family[:8],16)%5==0 else 'fit';group_id=fingerprint(['c61-premise',a])
        for label in range(3):
            _,ordinal,p,h=groups[a][label]
            parts[split].append(dict(id=f'snli-tr-{ordinal}',source='snli_train_cdb5c3d5',language='en',source_row=ordinal,family=family,group=group_id,premise=p,hypothesis=h,annotated_relation=LABELS[label],same_entity=None,same_predicate=None,explicit_contradiction=None,irrelevance=None,information_state=None,independently_reviewed=False))
    texts=[{fold(r[k]) for r in part for k in ('premise','hypothesis')} for part in parts.values()]
    if texts[0]&texts[1] or (texts[0]|texts[1])&protected or not all(parts.values()):raise ValueError('Isolation failed')
    counts['selected_three_way_groups']=len(selected);counts['selected_rows']=len(selected)*3
    return parts,dict(counts)


def main():
    import pyarrow.parquet as pq
    import pyarrow
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--payload',type=Path,required=True);p.add_argument('--audit',type=Path,required=True);a=p.parse_args()
    root=Path(__file__).resolve().parents[1];local=root/'data/datasets/dev_export/snli';manifest_path=root/'data/datasets/manifests/snli.json';m=json.loads(manifest_path.read_bytes());pin=m['files'][0];source=root/'data/datasets/raw/snli'/pin['path']
    if a.payload.resolve().parent!=local.resolve() or a.payload.exists() or a.audit.exists() or pin['partition']!='train' or len(m['files'])!=1:raise ValueError('Unsafe output or partition')
    if source.stat().st_size!=pin['bytes'] or sha(source.read_bytes())!=pin['sha256']:raise ValueError('Pinned source mismatch')
    f=pq.ParquetFile(source);meta=json.loads(f.schema_arrow.metadata[b'huggingface']);names=meta['info']['features']['label']['names']
    if names!=list(LABELS) or f.metadata.num_rows!=pin['rows'] or f.schema_arrow.names!=['premise','hypothesis','label']:raise ValueError('Parquet schema mismatch')
    # Only local development calibration/validation text and C60 source
    # inventory are used for exclusion. No formal eval labels are loaded.
    inputs={};protected=set()
    for domain in ('assin2','banking77','clinc150'):
        for split in ('calibration','validation'):
            path=root/'data/datasets/dev_export'/domain/(split+'.jsonl')
            raw=path.read_bytes();inputs[path.relative_to(root).as_posix()]=sha(raw)
            for r in read_jsonl(raw):protected.update(fold(r[k]) for k in ('premise','hypothesis','text') if isinstance(r.get(k),str))
    c60=root/'data/datasets/dev_export/assin2/c60-relation-corpus.json';raw=c60.read_bytes();inputs[c60.relative_to(root).as_posix()]=sha(raw)
    old=json.loads(raw);protected.update(fold(r[k]) for part in old['parts'].values() for r in part for k in ('premise','hypothesis'))
    parts,counts=select_groups((r for batch in f.iter_batches(batch_size=32768) for r in batch.to_pylist()),protected)
    if counts['source_rows']!=pin['rows']:raise ValueError('Incomplete source scan')
    payload=dict(schema=1,development_only=True,formal_qualification=False,training_approved=False,redistribution_allowed=False,source_manifest_sha256=sha(manifest_path.read_bytes()),source_file_sha256=pin['sha256'],parts=parts)
    encoded=(json.dumps(payload,ensure_ascii=False,sort_keys=True,indent=2)+'\n').encode('utf8');local.mkdir(parents=True,exist_ok=True)
    with a.payload.open('xb') as out:out.write(encoded)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,training_approved=False,source_license=m['license'],source_revision=m['revision'],source_sha256=pin['sha256'],source_manifest_sha256=payload['source_manifest_sha256'],builder_sha256=sha(Path(__file__).read_bytes()),pyarrow_version=pyarrow.__version__,protected_inputs=inputs,protected_text_keys=len(protected),counts=counts,partitions={s:dict(rows=len(rr),labels=dict(collections.Counter(r['annotated_relation'] for r in rr)),groups=len({r['group'] for r in rr}),families=len({r['family'] for r in rr}),inventory_sha256=fingerprint(rr)) for s,rr in parts.items()},local_payload_path=a.payload.resolve().relative_to(root).as_posix(),local_payload_sha256=sha(encoded),limitations=m['notes']+['No independent registered-text exclusion receipt, project-specific rights approval, or independent relation-dimension review. No weights fitted. Only sampled text-connected components are isolated; pretraining exposure and unsampled semantic overlap remain possible.'])
    with a.audit.open('x',encoding='utf8') as out:json.dump(report,out,ensure_ascii=False,indent=2,sort_keys=True);out.write('\n')
    print(json.dumps({'counts':counts,'partitions':report['partitions']},indent=2))


if __name__=='__main__':main()
