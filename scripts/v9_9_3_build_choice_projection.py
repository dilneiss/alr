#!/usr/bin/env python3
"""C50: compose a Choice retrieval-only projection from compatible v1 artifacts."""
import argparse
import hashlib
import json
import struct
from pathlib import Path

from v9_9_3_build_factual_specialist import decode


def sha(raw):return hashlib.sha256(raw).hexdigest()


def compose(base_raw,donor_raw):
    base,payload=decode(base_raw);donor,dp=decode(donor_raw);b,d=base['v95'],donor['v95']
    if payload!=dp or any(base.get(k)!=donor.get(k) for k in set(base)|set(donor) if k not in ('v95','provenance')):raise ValueError('Backbone mismatch')
    if any(b.get(k)!=d.get(k) for k in set(b)|set(d) if k not in ('sent_proj','sent_bias','model_tag')):raise ValueError('Donor modified non-projection weights or operating points')
    if not b.get('v96') or b['v96'].get('choice_projection') or b['v96'].get('factual_relation'):raise ValueError('Expected original V96 base')
    if d['sent_proj']['rows']!=b['sent_proj']['rows'] or d['sent_proj']['cols']!=b['sent_proj']['cols'] or len(d['sent_bias'])!=len(b['sent_bias']):raise ValueError('Projection shape mismatch')
    b['v96']['choice_projection']={'projection':d['sent_proj'],'bias':d['sent_bias']}
    b['model_tag']='v99_3_choice_projection_research';base['provenance']['trained_on']='v9_9_3_isolated_choice_projection'
    meta=json.dumps(base,ensure_ascii=False,separators=(',',':')).encode('utf8');section=struct.pack('<I',len(meta)|0x40000000)+meta+payload
    raw=b'ALRSR1\0\0'+struct.pack('<HI',3,len(section))+section
    return raw+hashlib.sha256(raw).digest()


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('base','donor','out','audit'):p.add_argument('--'+n,type=Path,required=True)
    a=p.parse_args()
    if a.out.exists() or a.audit.exists():raise ValueError('Experiment exists')
    b,d=a.base.read_bytes(),a.donor.read_bytes();raw=compose(b,d)
    with a.out.open('xb') as f:f.write(raw)
    report=dict(development_only=True,formal_qualification=False,promotion_eligible=False,base_sha256=sha(b),donor_sha256=sha(d),candidate_sha256=sha(raw),artifact=a.out.as_posix(),base_bytes=len(b),artifact_bytes=len(raw),container_version=3,section_flag=0x40000000,limitations=['Choice-only rank cosine; legacy cosine acceptance features preserved, but candidate identity and probability-dependent acceptance features can change.','All Choice callers use the same specialist; no dataset-specific routing.','C49 donor is reused without new fitting.'])
    with a.audit.open('x',encoding='utf8') as f:json.dump(report,f,indent=2);f.write('\n')
    print(json.dumps(report))


if __name__=='__main__':main()
