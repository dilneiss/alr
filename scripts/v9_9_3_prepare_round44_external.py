#!/usr/bin/env python3
"""Freeze previously unused external evaluation inventories; never read project final sets."""
import hashlib
import json
from pathlib import Path

import pyarrow.parquet as pq
import requests

from v9_9_3_relation_round43 import json_bytes, norm, read_jsonl, sha

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'target/round44/external'
SOURCES = {
    'assin1-ptbr': 'https://huggingface.co/datasets/nilc-nlp/assin/resolve/6535e48351178e07ade013b05b69f0e35cb28bbb/ptbr/test-00000-of-00001.parquet',
    **{f'anli-r{i}': f'https://huggingface.co/datasets/facebook/anli/resolve/8e4813d81f46d313dac7892e1c28076917cfcdf9/plain_text/test_r{i}-00000-of-00001.parquet' for i in range(1,4)},
}


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    if (OUT/'manifest.json').exists():
        raise FileExistsError('External inventory already frozen')
    prior = ROOT/'target/round43'
    pinned = 'e15b581d4eb1330db497e437787aad3a74265989c74679462dcc46470867bff6'
    if sha(prior/'manifest.json') != pinned:
        raise ValueError('Previous inventory changed')
    previous = json.loads((prior/'manifest.json').read_bytes())
    forbidden = set()
    for name in ('nli_train','nli_dev','inferbr_test','hans_test'):
        p=prior/(name+'.jsonl')
        if sha(p)!=previous['artifacts'][name]['sha256']:
            raise ValueError('Prior inventory changed')
        for row in read_jsonl(p):
            forbidden.update(norm(s) for s in (row['claim'],*row['records']))
    manifest = dict(prior_manifest_sha256=pinned, sources={}, frozen_before_predictions=True,
                    limitations=['Exact normalized text exclusion only, not proof of absence from historical backbone training.',
                                 'ASSIN1 news corpus is distinct from ASSIN2; its NONE label is non-entailment, not contradiction.',
                                 'ANLI is independently annotated adversarial NLI. No evaluation labels enter training or model selection.'])
    for name,url in SOURCES.items():
        p=OUT/(name+'.parquet')
        if p.exists():
            raise FileExistsError(p)
        with requests.get(url,timeout=90,stream=True) as response:
            response.raise_for_status()
            with p.open('xb') as f:
                for block in response.iter_content(chunk_size=65536):
                    f.write(block)
        table=pq.read_table(p)
        print(name, table.schema, flush=True)
        names=table.schema.names
        label_col='entailment_judgment' if 'entailment_judgment' in names else 'label'
        info=table.schema.metadata or {}
        hf=json.loads(info.get(b'huggingface',b'{}')).get('info',{}).get('features',{})
        labels=hf.get(label_col,{}).get('names')
        if not labels:
            raise ValueError(f'Missing label mapping: {name}')
        rows=[]
        for i,r in enumerate(table.to_pylist()):
            a,b=r['premise'].strip(),r['hypothesis'].strip()
            if not a or not b or norm(a) in forbidden or norm(b) in forbidden:
                continue
            lab=labels[r[label_col]].lower()
            if name.startswith('assin'):
                mapping={'none':0,'entailment':1,'paraphrase':1}
            else:
                mapping={'contradiction':0,'neutral':1,'entailment':2}
            if lab not in mapping:
                raise ValueError(f'Unexpected label {lab}')
            rows.append(dict(id=f'{name}:{i}', language='pt-BR' if name.startswith('assin') else 'en',
                             records=[a],claim=b,gold=mapping[lab],binary=name.startswith('assin')))
        if len(rows)<300:
            raise ValueError('Insufficient external inventory')
        dst=OUT/(name+'.jsonl')
        with dst.open('xb') as f:
            for row in rows:
                f.write(json_bytes(row)+b'\n')
        manifest['sources'][name]=dict(url=url,raw_sha256=sha(p),rows=len(rows),sha256=sha(dst),labels=labels)
    (OUT/'manifest.json').write_bytes(json_bytes(manifest)+b'\n')
    print('manifest_sha256',sha(OUT/'manifest.json'),flush=True)


if __name__=='__main__':
    main()
