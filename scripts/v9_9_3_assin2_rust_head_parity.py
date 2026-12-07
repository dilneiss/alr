"""Export pinned coefficients and compare Rust sparse scoring to NumPy.

Research only: Python still extracts features; no runtime model promotion.
"""
import argparse
import io
import json
import struct
import subprocess
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels, structural
from v9_9_3_assin2_selective_fusion import decisions, summarize
from v9_9_3_assin2_quantization import dequantize, BLOCK_SIZE
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify


def run(binary, output):
    import joblib
    import numpy as np
    from scipy.sparse import csr_matrix, hstack
    from scipy.special import expit

    audit = ROOT/'data/audit/v9/v9.9.3'
    report_paths = [audit/f'assin2-{name}-v1.json' for name in ('fresh-baselines','selective-fusion','quantization')]
    snapshots = {p:p.read_bytes() for p in report_paths}
    base, fusion, quant = (json.loads(snapshots[p]) for p in report_paths)
    verified = verify(ROOT)
    if quant['baseline_sha256'] != sha(snapshots[report_paths[0]]) or quant['fusion_sha256'] != sha(snapshots[report_paths[1]]) or quant['source_manifest_sha256'] != verified['manifest_sha256']:
        raise ValueError('report identity mismatch')
    model = ROOT/'target/assin2-fresh-baselines-v1/models.joblib'
    raw_model = model.read_bytes()
    if sha(raw_model) != base['model_sha256'] or sha(raw_model) != quant['model_sha256']:
        raise ValueError('local baseline digest mismatch')
    state = joblib.load(io.BytesIO(raw_model))
    binary_digest = sha(binary.read_bytes())
    output.mkdir(parents=True)
    names = ('structural_pair','lexical_pair')
    artifacts, results = {}, {}
    for bits in (8,16):
        archive = ROOT/f'target/assin2-quantization-v1/coefficients-int{bits}.npz'
        raw = archive.read_bytes()
        if sha(raw)!=quant['variants'][f'int{bits}']['sha256']:
            raise ValueError('coefficient archive digest mismatch')
        with np.load(io.BytesIO(raw),allow_pickle=False) as data:
            for n in names:
                q,s,b = data[n+'_codes'],data[n+'_scales'],data[n+'_bias']
                weights=dequantize(q,s)
                path=output/f'{n}-int{bits}.alrqcf'
                payload=struct.pack('<8sIIId',b'ALRQCF01',bits,len(q),BLOCK_SIZE,float(b[0]))+s.astype('<f4').tobytes()+q.astype('<i1' if bits==8 else '<i2').tobytes()
                with path.open('xb') as stream: stream.write(payload)
                artifacts[bits,n]=(path,sha(payload),weights,float(b[0]))
        results[f'int{bits}']=dict(artifact_bytes=sum(artifacts[bits,n][0].stat().st_size for n in names),
            artifacts={n:artifacts[bits,n][1] for n in names},roles={})
    dev=ROOT/'data/datasets/dev_export'/VERSION
    for role in ('calibration','validation'):
        raw=(dev/f'{role}.jsonl').read_bytes()
        if sha(raw)!=quant['partition_sha256'][role]: raise ValueError('partition drift')
        rows=[json.loads(line) for line in raw.splitlines() if line.strip()]
        y=labels(rows)
        texts={k:[normalized(row[k]) for row in rows] for k in ('premise','hypothesis')}
        structural_matrix=csr_matrix(state['scaler'].transform([structural(row) for row in rows]))
        blocks=[structural_matrix]
        for vectorizer in (state['word'],state['char']):
            a,b=(vectorizer.transform(texts[k]) for k in ('premise','hypothesis'))
            d=a-b
            blocks.extend([a,b,abs(d),a.multiply(b),d])
        matrices=dict(structural_pair=structural_matrix,lexical_pair=hstack(blocks,format='csr'))
        for matrix in matrices.values():
            matrix.sum_duplicates(); matrix.sort_indices()
        for bits in (8,16):
            actual, reference, errors = {},{},{}
            for n in names:
                path,digest,w,b=artifacts[bits,n]
                m=matrices[n]
                payload=''.join(json.dumps(list(zip(m.indices[m.indptr[i]:m.indptr[i+1]].tolist(),m.data[m.indptr[i]:m.indptr[i+1]].tolist())),allow_nan=False)+'\n' for i in range(m.shape[0]))
                completed=subprocess.run([str(binary.resolve()),str(path.resolve()),digest],input=payload,text=True,encoding='utf8',capture_output=True,check=True,timeout=120)
                p=np.asarray([float(line) for line in completed.stdout.splitlines()])
                expected=expit(m@w+b)
                if p.shape!=expected.shape or not np.isfinite(p).all(): raise ValueError('invalid Rust predictions')
                error=float(np.max(np.abs(p-expected)))
                if error>1e-12: raise ValueError(f'Rust probability parity failed: {error}')
                errors[n]=error; actual[n]=p.tolist(); reference[n]=expected.tolist()
            observed=decisions(*(actual[n] for n in names),fusion['selected_policy'])
            expected=decisions(*(reference[n] for n in names),fusion['selected_policy'])
            if observed!=expected or summarize(y,observed)!=quant['variants'][f'int{bits}']['roles'][role]['metrics']:
                raise ValueError('Rust decision parity failed')
            results[f'int{bits}']['roles'][role]=dict(rows=len(y),changed_decisions=0,max_probability_error=errors,metrics=summarize(y,observed))
    if verify(ROOT)!=verified or sha(binary.read_bytes())!=binary_digest or model.read_bytes()!=raw_model or any(p.read_bytes()!=v for p,v in snapshots.items()) or any(sha(path.read_bytes())!=digest for path,digest,_,_ in artifacts.values()):
        raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                reused_validation=True,python_feature_extraction=True,quantization_report_sha256=sha(snapshots[report_paths[2]]),
                binary_sha256=binary_digest,script_sha256=sha(Path(__file__).read_bytes()),variants=results)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('binary','output','out'): parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists(): parser.error('report already exists')
    report=run(args.binary,args.output)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps(report))
