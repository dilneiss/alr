"""Losslessly front-code frozen TF-IDF terms and deduplicate exact binary64 IDFs."""
import argparse
import json
import math
import struct
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, sha
from v9_9_3_assin2_rust_bundle import pack, prediction_error, replay, SECTION_LIMITS
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def read_vocab(data, compact=False):
    if len(data)>4*1024*1024 or data[:8]!=(b'ALRTFI02' if compact else b'ALRTFI01'):
        raise ValueError('invalid vocabulary envelope')
    pos=8
    def take(n):
        nonlocal pos
        if pos+n>len(data): raise ValueError('truncated vocabulary')
        out=data[pos:pos+n]; pos+=n; return out
    def u16(): return struct.unpack('<H',take(2))[0]
    def valid_idf(raw):
        value=struct.unpack('<d',raw)[0]
        if not math.isfinite(value) or not 1<=value<=100: raise ValueError('invalid IDF')
        return value
    groups=[]
    for limit in (20000,30000):
        count=struct.unpack('<I',take(4))[0]
        if not 1<=count<=limit: raise ValueError('invalid count')
        ids=[]; used=set(); previous=b''; entries=[]
        if compact:
            n=u16()
            if not 1<=n<=count: raise ValueError('invalid IDF count')
            ids=[take(8) for _ in range(n)]; values=[valid_idf(raw) for raw in ids]
            if any(a>=b for a,b in zip(values,values[1:])): raise ValueError('noncanonical IDF table')
        for _ in range(count):
            if compact:
                prefix,suffix,index=u16(),u16(),u16()
                if prefix>len(previous) or not 1<=suffix or prefix+suffix>1024 or index>=len(ids): raise ValueError('invalid entry')
                tail=take(suffix)
                if prefix<len(previous) and tail[0]<=previous[prefix]: raise ValueError('noncanonical prefix')
                term=previous[:prefix]+tail; idf=ids[index]; used.add(index)
            else:
                length=u16(); idf=take(8); valid_idf(idf)
                if not 1<=length<=1024: raise ValueError('invalid length')
                term=take(length)
            term.decode('utf8')
            if term<=previous: raise ValueError('original index order must be strictly sorted')
            entries.append((term,idf));previous=term
        if compact and len(used)!=len(ids): raise ValueError('unused IDF')
        groups.append(entries)
    if pos!=len(data): raise ValueError('trailing bytes')
    return groups


def encode_compact(groups):
    result=bytearray(b'ALRTFI02')
    for entries in groups:
        ids=sorted({idf for _,idf in entries}, key=lambda raw:struct.unpack('<d',raw)[0]); indices={v:i for i,v in enumerate(ids)}
        result.extend(struct.pack('<IH',len(entries),len(ids)));result.extend(b''.join(ids)); previous=b''
        for term,idf in entries:
            prefix=0
            while prefix<min(len(previous),len(term)) and previous[prefix]==term[prefix]: prefix+=1
            suffix=term[prefix:]; result.extend(struct.pack('<HHH',prefix,len(suffix),indices[idf]));result.extend(suffix);previous=term
    return bytes(result)


def unpack_bundle(data):
    if data[:8]!=b'ALRREL01' or len(data)<152: raise ValueError('invalid bundle')
    pos=152;parts=[]
    for i,limit in enumerate(SECTION_LIMITS):
        start=8+36*i;n=struct.unpack_from('<I',data,start)[0]
        if not 1<=n<=limit or pos+n>len(data): raise ValueError('invalid section length')
        part=data[pos:pos+n];pos+=n
        if sha(part)!=data[start+4:start+36].hex(): raise ValueError('section digest mismatch')
        parts.append(part)
    if pos!=len(data): raise ValueError('trailing bundle bytes')
    return parts


def run(binary, output):
    audit=ROOT/'data/audit/v9/v9.9.3'; prior_path=audit/'assin2-structural-scratch-v1.json';quant_path=audit/'assin2-quantization-v1.json';lex_path=audit/'assin2-rust-lexical-parity-v1.json'
    snapshots={p:p.read_bytes() for p in (prior_path,quant_path,lex_path)};prior,quant,lex=(json.loads(snapshots[p]) for p in (prior_path,quant_path,lex_path))
    verified=verify(ROOT)
    if verified['manifest_sha256']!=quant['source_manifest_sha256']: raise ValueError('dataset identity mismatch')
    pins={binary:sha(binary.read_bytes())};output.mkdir(parents=True)
    variants={};vocab_stats=None
    for width in ('int8','int16'):
        source=ROOT/f'target/assin2-bundle-replay-v1/relation-{width}.alrrel'; raw=source.read_bytes();pins[source]=sha(raw)
        if pins[source]!=prior['variants'][width]['bundle_sha256']: raise ValueError('bundle identity mismatch')
        parts=unpack_bundle(raw); original=parts[2]
        if sha(original)!=lex['vocabulary_sha256']: raise ValueError('vocabulary identity mismatch')
        groups=read_vocab(original);compact=encode_compact(groups)
        if read_vocab(compact,True)!=groups: raise ValueError('lossless vocabulary roundtrip failed')
        stats=dict(original_bytes=len(original),compact_bytes=len(compact),original_sha256=sha(original),compact_sha256=sha(compact),terms=[len(g) for g in groups],unique_idf=[len({idf for _,idf in g}) for g in groups])
        if vocab_stats is not None and stats!=vocab_stats: raise ValueError('vocabulary width mismatch')
        vocab_stats=stats
        parts[2]=compact; dest=output/f'relation-{width}.alrrel';packed=pack(parts)
        with dest.open('xb') as f:f.write(packed)
        pins[dest]=sha(packed);unpacked=unpack_bundle(packed)
        if unpacked!=parts: raise ValueError('bundle roundtrip mismatch')
        before=[str(binary.resolve()),str(source.resolve()),pins[source]];after=[str(binary.resolve()),str(dest.resolve()),pins[dest]]
        result=dict(original_bytes=len(raw),compact_bytes=len(packed),original_sha256=pins[source],compact_sha256=pins[dest],unchanged_section_sha256=[sha(parts[i]) for i in (0,1,3)],roles={})
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl';data=path.read_bytes();pins[path]=sha(data)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition drift')
            rows=[json.loads(line) for line in data.splitlines() if line.strip()];payload=''.join(json.dumps({k:r[k] for k in ('premise','hypothesis')},ensure_ascii=True)+'\n' for r in rows)
            a,b=replay(before,payload),replay(after,payload);error=prediction_error(a,b,len(rows));metrics=summarize(labels(rows),[r['decision'] for r in b])
            if error!=0 or metrics!=prior['variants'][width]['parity'][role]['metrics']: raise ValueError('prediction mismatch')
            result['roles'][role]=dict(rows=len(rows),max_probability_error=error,changed_decisions=0,metrics=metrics)
        variants[width]=result
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,debug_replay=True,prior_report_sha256=sha(snapshots[prior_path]),binary_sha256=pins[binary],script_sha256=sha(Path(__file__).read_bytes()),vocabulary=vocab_stats,variants=variants)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','output','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary,args.output)
    with args.out.open('x',encoding='utf8') as f:json.dump(report,f,indent=2,sort_keys=True,allow_nan=False);f.write('\n')
    print(json.dumps(report))
