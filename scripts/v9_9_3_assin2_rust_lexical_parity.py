"""Export the frozen vocabulary and replay normalized text in Rust.

Python supplies normalized text and an independent numerical reference only.
The Rust process computes all features, both probabilities and the decision.
"""
import argparse
import io
import json
import struct
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels, structural
from v9_9_3_assin2_quantization import dequantize
from v9_9_3_assin2_selective_fusion import decisions, summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def export_vocab(state):
    payload = bytearray(b'ALRTFI01')
    counts = {}
    for name in ('word', 'char'):
        vectorizer = state[name]
        terms = vectorizer.get_feature_names_out()
        idf = vectorizer.idf_
        counts[name] = len(terms)
        payload.extend(struct.pack('<I', len(terms)))
        for i, term in enumerate(terms):
            if vectorizer.vocabulary_[term] != i:
                raise ValueError('noncanonical vocabulary index')
            encoded = term.encode('utf-8')
            payload.extend(struct.pack('<Hd',len(encoded),float(idf[i])))
            payload.extend(encoded)
    return bytes(payload), counts


def run(binary, output):
    import joblib
    import numpy as np
    from scipy.sparse import csr_matrix, hstack
    from scipy.special import expit

    audit = ROOT/'data/audit/v9/v9.9.3'
    files = [audit/f'assin2-{name}-v1.json' for name in ('fresh-baselines','selective-fusion','quantization','rust-head-parity','rust-relation-parity')]
    snapshots = {p:p.read_bytes() for p in files}
    base,fusion,quant,head_report,prior = (json.loads(snapshots[p]) for p in files)
    verified=verify(ROOT)
    for report,key,source in [(fusion,'baseline_sha256',files[0]),(quant,'fusion_sha256',files[1]),(head_report,'quantization_report_sha256',files[2]),(prior,'prior_report_sha256',files[3])]:
        if report[key]!=sha(snapshots[source]): raise ValueError('report chain mismatch')
    if base['source_manifest_sha256']!=verified['manifest_sha256'] or quant['source_manifest_sha256']!=verified['manifest_sha256']:
        raise ValueError('dataset identity mismatch')
    model=ROOT/'target/assin2-fresh-baselines-v1/models.joblib'
    raw=model.read_bytes()
    if sha(raw)!=base['model_sha256'] or sha(raw)!=quant['model_sha256']: raise ValueError('model digest mismatch')
    state=joblib.load(io.BytesIO(raw))
    pins={model:sha(raw),binary:sha(binary.read_bytes())}
    output.mkdir(parents=True)
    vocab=output/'vocabulary.alrtfi'
    vocabulary,counts=export_vocab(state)
    with vocab.open('xb') as stream: stream.write(vocabulary)
    pins[vocab]=sha(vocabulary)
    config=ROOT/'target/assin2-rust-relation-v1/config.json'
    pins[config]=sha(config.read_bytes())
    if pins[config]!=prior['config_sha256']: raise ValueError('config digest mismatch')
    results={}
    for bits in (8,16):
        key=f'int{bits}'
        archive=ROOT/f'target/assin2-quantization-v1/coefficients-{key}.npz'
        raw=archive.read_bytes(); pins[archive]=sha(raw)
        if pins[archive]!=quant['variants'][key]['sha256']: raise ValueError('archive digest mismatch')
        names=('structural_pair','lexical_pair')
        with np.load(io.BytesIO(raw),allow_pickle=False) as data:
            weights={n:dequantize(data[n+'_codes'],data[n+'_scales']) for n in names}
            bias={n:float(data[n+'_bias'][0]) for n in names}
        heads=[ROOT/f'target/assin2-rust-head-v1-final/{name}-{key}.alrqcf' for name in names]
        args=[str(binary.resolve())]
        for name,path in zip(names,heads):
            pins[path]=sha(path.read_bytes())
            if pins[path]!=head_report['variants'][key]['artifacts'][name]: raise ValueError('head digest mismatch')
            args.extend([str(path.resolve()),pins[path]])
        for path in (vocab,config): args.extend([str(path.resolve()),pins[path]])
        results[key]=dict(total_asset_bytes=sum(p.stat().st_size for p in [*heads,vocab,config]),roles={})
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            raw=path.read_bytes(); pins[path]=sha(raw)
            if pins[path]!=quant['partition_sha256'][role]: raise ValueError('partition digest mismatch')
            rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
            y=labels(rows)
            texts={k:[normalized(row[k]) for row in rows] for k in ('premise','hypothesis')}
            s=state['scaler'].transform([structural(row) for row in rows]); blocks=[csr_matrix(s)]
            for v in (state['word'],state['char']):
                a,b=(v.transform(texts[k]) for k in ('premise','hypothesis'))
                d=a-b; blocks.extend([a,b,abs(d),a.multiply(b),d])
            matrix=hstack(blocks,format='csr');matrix.sum_duplicates();matrix.sort_indices()
            expected_s=expit(s@weights['structural_pair']+bias['structural_pair'])
            expected_l=expit(matrix@weights['lexical_pair']+bias['lexical_pair'])
            payload=''.join(json.dumps(dict(premise=a,hypothesis=b),ensure_ascii=True)+'\n' for a,b in zip(texts['premise'],texts['hypothesis']))
            replay=subprocess.run(args,input=payload,text=True,encoding='utf8',capture_output=True,check=True,timeout=180)
            actual=[json.loads(line) for line in replay.stdout.splitlines()]
            if len(actual)!=len(rows): raise ValueError('missing rows')
            max_feature_error=0.; compared=0
            for i,r in enumerate(actual):
                a=dict(r['features']); b=dict(zip(matrix.indices[matrix.indptr[i]:matrix.indptr[i+1]],matrix.data[matrix.indptr[i]:matrix.indptr[i+1]]))
                if len(a)!=len(r['features']) or any(k<0 or k>=matrix.shape[1] for k in a) or not all(np.isfinite(v) for v in a.values()): raise ValueError('invalid sparse output')
                indices=a.keys()|b.keys(); compared+=len(indices)
                max_feature_error=max(max_feature_error,max((abs(a.get(k,0.)-b.get(k,0.)) for k in indices),default=0.))
            errors=dict(features=float(max_feature_error),structural_probability=float(np.max(np.abs(np.asarray([r['structural_probability'] for r in actual])-expected_s))),lexical_probability=float(np.max(np.abs(np.asarray([r['lexical_probability'] for r in actual])-expected_l))))
            predicted=[r['decision'] for r in actual]
            if not all(np.isfinite(v) and v<=1e-12 for v in errors.values()) or predicted!=decisions(expected_s.tolist(),expected_l.tolist(),fusion['selected_policy']) or summarize(y,predicted)!=quant['variants'][key]['roles'][role]['metrics']:
                raise ValueError(f'parity failure {key}/{role}: {errors}')
            results[key]['roles'][role]=dict(rows=len(rows),compared_sparse_values=compared,changed_decisions=0,max_error=errors,metrics=summarize(y,predicted))
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                normalized_text_inference_in_rust=True,normalization_in_python=True,prior_report_sha256=sha(snapshots[files[4]]),binary_sha256=pins[binary],script_sha256=sha(Path(__file__).read_bytes()),
                vocabulary_sha256=pins[vocab],vocabulary_bytes=len(vocabulary),vocabulary_counts=counts,config_sha256=pins[config],variants=results)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','output','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary,args.output)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps(report))
