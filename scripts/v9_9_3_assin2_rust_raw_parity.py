"""Compare raw-text Rust replay to Python-normalized Rust replay, pinned assets.

This is a development diagnostic, not a new independent qualification.
Only the existing grouped calibration and validation partitions are read.
"""
import argparse
import json
import subprocess
import unicodedata
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels
from v9_9_3_assin2_selective_fusion import summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def replay(args, rows, raw=False):
    payload = ''.join(json.dumps(row, ensure_ascii=True)+'\n' for row in rows)
    result = subprocess.run(args+(['--raw'] if raw else []), input=payload,
                            text=True, encoding='utf8', capture_output=True,
                            check=True, timeout=120)
    output = [json.loads(line) for line in result.stdout.splitlines()]
    if len(output) != len(rows):
        raise ValueError('missing replay observations')
    return output


def pair(row, transform=lambda x:x):
    return {k:transform(row[k]) for k in ('premise','hypothesis')}


def variant(text):
    return '\t '+unicodedata.normalize('NFD', normalized(text).upper()).replace(' ', '\u00a0\t  ')+'\n'


def run(binary):
    audit=ROOT/'data/audit/v9/v9.9.3'
    files=[audit/f'assin2-{n}-v1.json' for n in ('rust-head-parity','rust-relation-parity','rust-lexical-parity','quantization')]
    snapshots={p:p.read_bytes() for p in files}
    heads,relation,prior,quant=(json.loads(snapshots[p]) for p in files)
    if (prior['prior_report_sha256']!=sha(snapshots[files[1]]) or relation['prior_report_sha256']!=sha(snapshots[files[0]])
        or heads['quantization_report_sha256']!=sha(snapshots[files[3]])):
        raise ValueError('report identity mismatch')
    verified=verify(ROOT)
    if quant['source_manifest_sha256']!=verified['manifest_sha256']:
        raise ValueError('dataset identity mismatch')
    pins={binary:sha(binary.read_bytes())}
    vocab=ROOT/'target/assin2-rust-lexical-v1/vocabulary.alrtfi'
    config=ROOT/'target/assin2-rust-relation-v1/config.json'
    for path,digest in [(vocab,prior['vocabulary_sha256']),(config,prior['config_sha256'])]:
        pins[path]=sha(path.read_bytes())
        if pins[path]!=digest: raise ValueError('asset digest mismatch')
    results={}
    for bits in (8,16):
        name=f'int{bits}'
        args=[str(binary.resolve())]
        for head in ('structural_pair','lexical_pair'):
            path=ROOT/f'target/assin2-rust-head-v1-final/{head}-{name}.alrqcf'
            pins[path]=sha(path.read_bytes())
            if pins[path]!=heads['variants'][name]['artifacts'][head]: raise ValueError('head digest mismatch')
            args.extend([str(path.resolve()),pins[path]])
        for path in (vocab,config): args.extend([str(path.resolve()),pins[path]])
        results[name]={}
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            raw=path.read_bytes();pins[path]=sha(raw)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition digest mismatch')
            rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
            # One process per input variant and partition; no per-row reloads.
            reference=replay(args,[pair(r,normalized) for r in rows])
            original=replay(args,[pair(r) for r in rows],True)
            transformed=replay(args,[pair(r,variant) for r in rows],True)
            for i,(expected,a,b) in enumerate(zip(reference,original,transformed)):
                if expected['premise_normalized']!=normalized(rows[i]['premise']) or expected['hypothesis_normalized']!=normalized(rows[i]['hypothesis']):
                    raise ValueError('reference normalization drift')
                if a!=expected or b!=expected:
                    raise ValueError(f'raw replay parity failure {name}/{role} row {i+1}')
            metrics=summarize(labels(rows),[r['decision'] for r in original])
            if metrics!=prior['variants'][name]['roles'][role]['metrics']:
                raise ValueError('previous metric mismatch')
            results[name][role]=dict(rows=len(rows),raw_and_transformed_pairs=2*len(rows),
                normalized_strings_compared=4*len(rows),feature_values_compared=2*sum(len(r['features']) for r in reference),
                changed_decisions=0,metrics=metrics)
        rejected=0
        for bad in ('', '   ', 'a\x00b', '\u0130', '\u00df', '\U0001f600', '\u6771\u4eac', 'x\u0301', 'a\u0301\u0308','x'*16385):
            result=subprocess.run(args+['--raw'],input=json.dumps(dict(premise=bad,hypothesis='a'))+'\n',
                                  text=True,encoding='utf8',capture_output=True,timeout=30)
            if result.returncode==0 or result.stdout: raise ValueError('unsupported input accepted')
            rejected+=1
        results[name]['unsupported_inputs_rejected']=rejected
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()):
        raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
        scoped_raw_text_inference_in_rust=True,python_reference_only=True,unicode_scope='Portuguese/Latin subset; unsupported input rejected',
        prior_report_sha256=sha(snapshots[files[2]]),binary_sha256=pins[binary],script_sha256=sha(Path(__file__).read_bytes()),variants=results)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--out',type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps(report))
