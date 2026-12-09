#!/usr/bin/env python3
"""Document-disjoint, independently annotated retrieval inventories.

Use SciFact rationale sentence annotations and FaQuAD answer offsets; these
supervise retrieval, NOT factual entailment or exact Decision scores. Do not
load the SciFact test split or any ALR final evaluation data. Original public
source bytes and split manifests remain content-addressed under target/round45.
"""
from __future__ import annotations
import hashlib
import io
import json
import tarfile
from pathlib import Path
import requests
from v9_9_3_relation_round43 import json_bytes, sha, norm, checked, read_jsonl

ROOT=Path(__file__).resolve().parents[1]
OUT=ROOT/'target/round45/document'
SOURCES={'scifact':'https://scifact.s3-us-west-2.amazonaws.com/release/latest/data.tar.gz',
         'faquad':'https://raw.githubusercontent.com/liafacom/faquad/6ad978f20672bb41625b3b71fbe4a88b893d0a86/data/dataset.json'}

def download(name):
    response=requests.get(SOURCES[name],timeout=60)
    response.raise_for_status()
    path=OUT/(name+('.tar.gz' if name=='scifact' else '.json'))
    with path.open('xb') as f:f.write(response.content)
    return path

def digest(s):return hashlib.sha256(s.encode()).hexdigest()
def byte_span(doc,start,end):return [len(doc[:start].encode()),len(doc[:end].encode())]
def read_member(archive,name):
    member=archive.getmember('data/'+name)
    if not member.isfile() or member.size>100_000_000:raise ValueError('Invalid archive member')
    with archive.extractfile(member) as f:return [json.loads(line) for line in f if line.strip()]

def science(path):
    with tarfile.open(path,'r:gz') as archive:
        corpus={str(r['doc_id']):r for r in read_member(archive,'corpus.jsonl')}
        train=read_member(archive,'claims_train.jsonl');test=read_member(archive,'claims_dev.jsonl')
    train_claims={norm(r['claim']) for r in train}
    test_docs={str(d) for r in test for d in r['evidence']}
    # Group by document, and remove the entire public validation document
    # set from training and internal development.
    rows={'train':[],'dev':[],'external_en':[]}
    for split,source in [('train',train),('external_en',test)]:
        for r in source:
            if split=='external_en' and norm(r['claim']) in train_claims:continue
            for key,sets in r['evidence'].items():
                if split=='train' and key in test_docs:continue
                doc=corpus[key];sentences=doc['abstract'];text=' '.join(sentences)
                offsets=[];i=0
                for s in sentences:offsets.append(byte_span(text,i,i+len(s)));i+=len(s)+1
                positives=sorted({j for g in sets for j in g['sentences']})
                if not positives or any(j>=len(offsets) for j in positives):continue
                label={g['label'] for g in sets}
                if len(label)!=1:continue
                dest=split if split!='train' else ('dev' if int(digest(key)[:8],16)%5==0 else 'train')
                rows[dest].append(dict(id=f'scifact:{r["id"]}:{key}',group='scifact:'+key,language='en',claim=r['claim'],document=text,spans=[offsets[j] for j in positives],relation=next(iter(label))))
    # A claim with multiple annotated documents must not cross internal splits.
    dev_claims={norm(r['claim']) for r in rows['dev']}
    rows['train']=[r for r in rows['train'] if norm(r['claim']) not in dev_claims]
    return rows

def portuguese(path):
    rows={'train':[],'dev':[],'external_pt':[]}
    raw=json.loads(path.read_bytes())
    for entry in raw['data']:
        group='faquad:'+digest(norm(entry['title']))
        partition=int(digest(group)[:8],16)%10
        dest='external_pt' if partition<2 else ('dev' if partition<4 else 'train')
        for paragraph in entry['paragraphs']:
            doc=paragraph['context']
            for q in paragraph['qas']:
                spans=[]
                for answer in q['answers']:
                    start=answer['answer_start'];end=start+len(answer['text'])
                    if doc[start:end]==answer['text']:spans.append(byte_span(doc,start,end))
                if not spans:continue
                rows[dest].append(dict(id='faquad:'+q['id'],group=group,language='pt-BR',claim=q['question'],document=doc,spans=sorted(set(map(tuple,spans)))))
    return rows

def main():
    OUT.mkdir(parents=True,exist_ok=False)
    paths={name:download(name) for name in SOURCES}
    a=science(paths['scifact']);b=portuguese(paths['faquad']);combined={k:a.get(k,[])+b.get(k,[]) for k in ('train','dev','external_en','external_pt')}
    # Also exclude exact document/claim overlaps against previously exposed
    # training/development and test inventories. Historical near-duplicate
    # or backbone contamination is not ruled out by this operation.
    prior=ROOT/'target/round43';m=json.loads(checked(prior/'manifest.json','e15b581d4eb1330db497e437787aad3a74265989c74679462dcc46470867bff6').read_bytes())
    seen=set()
    for name,meta in m['artifacts'].items():
        for r in read_jsonl(checked(prior/(name+'.jsonl'),meta['sha256'])):seen.update(norm(t) for t in [r['claim'],*r['records']])
    ext44=ROOT/'target/round44/external';m44=json.loads(checked(ext44/'manifest.json','5b345235b040bd30a661d67b92b4f89d3ff80a6679e5cbf90e067424fe56216f').read_bytes())
    for name,meta in m44['sources'].items():
        for r in read_jsonl(checked(ext44/(name+'.jsonl'),meta['sha256'])):seen.update(norm(t) for t in [r['claim'],*r['records']])
    for k in combined:combined[k]=[r for r in combined[k] if norm(r['claim']) not in seen and norm(r['document']) not in seen]
    forbidden=set();man={}
    # Hold out public external partitions first; internal dev then train.
    for k in ('external_en','external_pt','dev','train'):
        combined[k]=[r for r in combined[k] if not {norm(r['claim']),norm(r['document']),r['group']} & forbidden]
        selected=sorted(combined[k],key=lambda r:digest(r['id']))
        if len(selected)<40:raise ValueError('Insufficient disjoint inventory '+k)
        # Freeze all eligible examples, not just conveniently short docs.
        forbidden.update(t for r in selected for t in (norm(r['claim']),norm(r['document']),r['group']))
        p=OUT/(k+'.jsonl')
        with p.open('xb') as f:
            for r in selected:f.write(json_bytes(r)+b'\n')
        man[k]=dict(rows=len(selected),sha256=sha(p),groups=len({r['group'] for r in selected}))
    manifest=dict(sources={k:{'url':SOURCES[k],'sha256':sha(p)} for k,p in paths.items()},artifacts=man,builder_sha256=sha(Path(__file__)),frozen_before_predictions=True,limitations=['FaQuAD is a title-disjoint new split of its published corpus, not the original official test split.','SciFact uses public validation, not hidden test.','Only annotated rationale/answer spans supervise retrieval; unannotated windows are not necessarily irrelevant.','Historical backbone contamination cannot be ruled out. Exact normalized text and group exclusion only.'])
    (OUT/'manifest.json').write_bytes(json_bytes(manifest)+b'\n');print(manifest,flush=True);print('sha256',sha(OUT/'manifest.json'),flush=True)

if __name__=='__main__':main()
