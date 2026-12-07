"""Replay normalized text through Rust structural features and selective policy.

Lexical scores and normalization still originate in Python. No new training,
threshold selection, protected inputs, or production authorization.
"""
import argparse
import io
import json
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels, structural
from v9_9_3_assin2_quantization import dequantize
from v9_9_3_assin2_selective_fusion import decisions, summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def run(binary, output):
    import joblib
    import numpy as np
    from scipy.sparse import csr_matrix, hstack
    from scipy.special import expit

    audit = ROOT/'data/audit/v9/v9.9.3'
    files = [audit/f'assin2-{name}-v1.json' for name in ('fresh-baselines','selective-fusion','quantization','rust-head-parity')]
    snapshots = {p:p.read_bytes() for p in files}
    baseline, fusion, quant, prior = (json.loads(snapshots[p]) for p in files)
    verified = verify(ROOT)
    if (baseline['source_manifest_sha256'] != verified['manifest_sha256']
        or fusion['baseline_sha256'] != sha(snapshots[files[0]])
        or quant['fusion_sha256'] != sha(snapshots[files[1]])
        or prior['quantization_report_sha256'] != sha(snapshots[files[2]])):
        raise ValueError('provenance mismatch')
    model = ROOT/'target/assin2-fresh-baselines-v1/models.joblib'
    raw_model = model.read_bytes()
    if sha(raw_model) != baseline['model_sha256'] or sha(raw_model) != quant['model_sha256']:
        raise ValueError('local baseline digest mismatch')
    state = joblib.load(io.BytesIO(raw_model))
    binary_digest = sha(binary.read_bytes())
    output.mkdir(parents=True)
    config = output/'config.json'
    config_bytes = json.dumps(dict(scaler=dict(mean=state['scaler'].mean_.tolist(),scale=state['scaler'].scale_.tolist()),policy=fusion['selected_policy']),sort_keys=True,allow_nan=False).encode()
    with config.open('xb') as stream: stream.write(config_bytes)
    pins = {model:sha(raw_model), binary:binary_digest,config:sha(config_bytes)}
    results = {}
    for bits in (8,16):
        key=f'int{bits}'
        archive=ROOT/f'target/assin2-quantization-v1/coefficients-{key}.npz'
        raw=archive.read_bytes()
        if sha(raw)!=quant['variants'][key]['sha256']: raise ValueError('coefficient digest mismatch')
        pins[archive]=sha(raw)
        with np.load(io.BytesIO(raw),allow_pickle=False) as data:
            weights={n:dequantize(data[n+'_codes'],data[n+'_scales']) for n in ('structural_pair','lexical_pair')}
            bias={n:float(data[n+'_bias'][0]) for n in weights}
        head=ROOT/f'target/assin2-rust-head-v1-final/structural_pair-{key}.alrqcf'
        digest=sha(head.read_bytes())
        if digest!=prior['variants'][key]['artifacts']['structural_pair']: raise ValueError('head digest mismatch')
        pins[head]=digest
        results[key]={}
        for role in ('calibration','validation'):
            path=ROOT/'data/datasets/dev_export'/VERSION/f'{role}.jsonl'
            raw=path.read_bytes()
            if sha(raw)!=quant['partition_sha256'][role]: raise ValueError('partition drift')
            pins[path]=sha(raw)
            rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
            y=labels(rows)
            texts={k:[normalized(row[k]) for row in rows] for k in ('premise','hypothesis')}
            features=np.asarray([structural(row) for row in rows]); scaled=state['scaler'].transform(features)
            blocks=[csr_matrix(scaled)]
            for v in (state['word'],state['char']):
                a,b=(v.transform(texts[k]) for k in ('premise','hypothesis'))
                d=a-b; blocks.extend([a,b,abs(d),a.multiply(b),d])
            lexical=expit(hstack(blocks,format='csr')@weights['lexical_pair']+bias['lexical_pair'])
            expected=expit(scaled@weights['structural_pair']+bias['structural_pair'])
            payload=''.join(json.dumps(dict(premise=a,hypothesis=b,lexical=float(p)),ensure_ascii=True,allow_nan=False)+'\n' for a,b,p in zip(texts['premise'],texts['hypothesis'],lexical))
            replay=subprocess.run([str(binary.resolve()),str(head.resolve()),digest,str(config.resolve()),sha(config_bytes)],input=payload,text=True,encoding='utf8',capture_output=True,check=True,timeout=120)
            actual=[json.loads(line) for line in replay.stdout.splitlines()]
            if len(actual)!=len(rows): raise ValueError('missing predictions')
            f=np.asarray([r['features'] for r in actual]); s=np.asarray([[v for _,v in r['scaled']] for r in actual]); p=np.asarray([r['probability'] for r in actual])
            if f.shape!=features.shape or s.shape!=scaled.shape or p.shape!=expected.shape: raise ValueError('shape mismatch')
            if not all(np.isfinite(a).all() for a in (f,s,p)): raise ValueError('nonfinite output')
            errors=dict(features=float(np.max(np.abs(f-features))),scaled=float(np.max(np.abs(s-scaled))),probability=float(np.max(np.abs(p-expected))))
            predicted=[r['decision'] for r in actual]
            if max(errors.values())>1e-12 or predicted!=decisions(expected.tolist(),lexical.tolist(),fusion['selected_policy']) or summarize(y,predicted)!=quant['variants'][key]['roles'][role]['metrics']:
                raise ValueError(f'parity failure {key}/{role}: {errors}')
            results[key][role]=dict(rows=len(rows),feature_values=13*len(rows),changed_decisions=0,max_error=errors,metrics=summarize(y,predicted))
    if verify(ROOT)!=verified or any(sha(p.read_bytes())!=d for p,d in pins.items()) or any(p.read_bytes()!=v for p,v in snapshots.items()): raise ValueError('source drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,reused_validation=True,
                normalization_in_python=True,lexical_scores_in_python=True,structural_features_in_rust=True,policy_in_rust=True,
                binary_sha256=binary_digest,config_sha256=sha(config_bytes),prior_report_sha256=sha(snapshots[files[3]]),script_sha256=sha(Path(__file__).read_bytes()),variants=results)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','output','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report exists')
    report=run(args.binary,args.output)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False); stream.write('\n')
    print(json.dumps(report))
