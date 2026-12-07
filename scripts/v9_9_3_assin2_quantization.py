"""Offline coefficient quantization of pinned ASSIN2 binary baselines.

Compare fixed block-wise INT8/INT16 representations against float64 using
the same feature matrices and frozen selective policy. No retraining or
threshold tuning; this does not export a deployable ALR artifact.
"""
from __future__ import annotations

import argparse
import io
import json
import math
from pathlib import Path

from v9_9_3_audit_dev_partitions import ROOT, normalized, sha
from v9_9_3_assin2_fresh_baselines import labels, structural
from v9_9_3_assin2_selective_fusion import decisions, summarize
from v9_9_3_group_assin2 import VERSION
from v9_9_3_verify_group_assin2 import verify

BLOCK_SIZE = 256


def quantize(values, bits, block_size=BLOCK_SIZE):
    import numpy as np
    values = np.asarray(values, dtype=np.float64)
    if bits not in (8, 16) or values.ndim != 1 or not len(values) or block_size <= 0 or not np.isfinite(values).all():
        raise ValueError('invalid quantization input')
    limit = (1 << (bits-1))-1
    dtype = np.int8 if bits == 8 else np.int16
    codes = np.empty(len(values), dtype=dtype)
    scales = []
    for offset in range(0,len(values),block_size):
        block = values[offset:offset+block_size]
        peak = float(np.max(np.abs(block)))
        scale = np.float32(peak/limit if peak else 1.)
        if not math.isfinite(float(scale)) or scale <= 0:
            raise ValueError('unrepresentable quantization scale')
        codes[offset:offset+len(block)] = np.clip(np.rint(block/float(scale)),-limit,limit).astype(dtype)
        scales.append(scale)
    return codes,np.asarray(scales,dtype=np.float32)


def dequantize(codes, scales, block_size=BLOCK_SIZE):
    import numpy as np
    if codes.ndim != 1 or not len(codes) or block_size <= 0 or scales.shape != ((len(codes)+block_size-1)//block_size,) or not np.isfinite(scales).all() or np.any(scales<=0) or codes.dtype not in (np.dtype('int8'),np.dtype('int16')):
        raise ValueError('invalid quantized coefficients')
    if np.any(codes == np.iinfo(codes.dtype).min):
        raise ValueError('noncanonical symmetric coefficient')
    return codes.astype(np.float64)*np.repeat(scales.astype(np.float64),block_size)[:len(codes)]


def run(root, baseline_path, fusion_path, work, output):
    import joblib
    import numpy as np
    from scipy.sparse import csr_matrix,hstack
    from scipy.special import expit
    from threadpoolctl import threadpool_limits

    if output.exists():
        raise FileExistsError('output directory exists')
    baseline_bytes,fusion_bytes = baseline_path.read_bytes(),fusion_path.read_bytes()
    baseline,fusion = json.loads(baseline_bytes),json.loads(fusion_bytes)
    verified = verify(root)
    model_bytes = (work/'models.joblib').read_bytes()
    if (sha(model_bytes)!=baseline['model_sha256'] or fusion['model_sha256']!=baseline['model_sha256']
        or fusion['baseline_sha256']!=sha(baseline_bytes) or baseline['source_manifest_sha256']!=verified['manifest_sha256']
        or fusion['partition_sha256']!=baseline['partition_sha256'] or fusion['formal_qualification']):
        raise ValueError('source identity mismatch')
    # Only load the locally generated, digest-pinned baseline model.
    state = joblib.load(io.BytesIO(model_bytes))
    policy = fusion['selected_policy']
    names = ('structural_pair','lexical_pair')
    captures = {}
    for n in names:
        raw = (work/f'{n}.json').read_bytes()
        if sha(raw)!=baseline['models'][n]['prediction_sha256'] or sha(raw)!=fusion['prediction_sha256'][n]:
            raise ValueError('prediction drift')
        captures[n] = json.loads(raw)
    weights = {n:state['models'][n].coef_.ravel() for n in names}
    bias = {n:float(state['models'][n].intercept_[0]) for n in names}
    variants = {}
    output.mkdir(parents=True)
    for bits in (8,16):
        arrays = {}
        for n in names:
            q,s = quantize(weights[n],bits)
            arrays[n+'_codes'],arrays[n+'_scales'],arrays[n+'_bias'] = q,s,np.asarray([bias[n]],dtype=np.float64)
        path = output/f'coefficients-int{bits}.npz'
        with path.open('xb') as stream:
            np.savez(stream,**arrays)
        with np.load(path,allow_pickle=False) as archive:
            restored = {n:dequantize(archive[n+'_codes'],archive[n+'_scales']) for n in names}
        variants[bits] = dict(weights=restored,report=dict(coefficient_payload_bytes=sum(a.nbytes for a in arrays.values()),
            archive_bytes=path.stat().st_size,sha256=sha(path.read_bytes()),roles={}))
    dev = root/'data/datasets/dev_export'/VERSION
    with threadpool_limits(limits=1):
        for role in ('calibration','validation'):
            raw = (dev/f'{role}.jsonl').read_bytes()
            if sha(raw)!=baseline['partition_sha256'][role]:
                raise ValueError('dataset drift')
            rows = [json.loads(line) for line in raw.splitlines() if line.strip()]
            y = labels(rows)
            texts = {k:[normalized(row[k]) for row in rows] for k in ('premise','hypothesis')}
            base = csr_matrix(state['scaler'].transform([structural(row) for row in rows]))
            blocks = [base]
            for vectorizer in (state['word'],state['char']):
                a,b = (vectorizer.transform(texts[k]) for k in ('premise','hypothesis'))
                d = a-b
                blocks.extend([a,b,abs(d),a.multiply(b),d])
            matrices = dict(structural_pair=base,lexical_pair=hstack(blocks,format='csr'))
            reference = {}
            for n in names:
                if captures[n][role]['labels'] != y:
                    raise ValueError('label order mismatch')
                p = expit(matrices[n]@weights[n]+bias[n])
                if not np.allclose(p,captures[n][role]['probabilities'],rtol=0,atol=1e-12):
                    raise ValueError('float64 prediction parity failed')
                reference[n] = p.tolist()
            original = decisions(*(reference[n] for n in names),policy)
            if summarize(y,original)!=fusion[role]:
                raise ValueError('frozen policy parity failed')
            for bits,variant in variants.items():
                probs = {n:expit(matrices[n]@variant['weights'][n]+bias[n]).tolist() for n in names}
                selected = decisions(*(probs[n] for n in names),policy)
                variant['report']['roles'][role] = dict(metrics=summarize(y,selected),
                    changed_decisions=sum(a!=b for a,b in zip(original,selected)),
                    newly_accepted=sum(a is None and b is not None for a,b in zip(original,selected)),
                    lost_acceptances=sum(a is not None and b is None for a,b in zip(original,selected)),
                    probability_error={n:dict(max_abs=float(np.max(np.abs(np.asarray(probs[n])-reference[n]))),
                    mean_abs=float(np.mean(np.abs(np.asarray(probs[n])-reference[n])))) for n in names})
    if verify(root)!=verified or sha((work/'models.joblib').read_bytes())!=sha(model_bytes) or baseline_path.read_bytes()!=baseline_bytes or fusion_path.read_bytes()!=fusion_bytes:
        raise ValueError('input drift')
    return dict(schema=1,development_only=True,formal_qualification=False,promotion_eligible=False,runtime_artifact=False,
                reused_validation=True,baseline_sha256=sha(baseline_bytes),fusion_sha256=sha(fusion_bytes),model_sha256=sha(model_bytes),
                source_manifest_sha256=verified['manifest_sha256'],partition_sha256=baseline['partition_sha256'],prediction_sha256=fusion['prediction_sha256'],
                script_sha256=sha(Path(__file__).read_bytes()),block_size=BLOCK_SIZE,frozen_policy=policy,
                float64_coefficient_payload_bytes=sum(w.nbytes for w in weights.values())+8*len(names),
                variants={f'int{bits}':v['report'] for bits,v in variants.items()},
                limitations=['Only coefficients quantized; vocabulary, IDF and scaler excluded from size comparison.', 'Python sparse floating-point inference after dequantization, not integer or Rust runtime inference.', 'Reused development data; no scientific qualification.'])


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('baseline','fusion','work','output','out'):
        parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if args.out.exists():
        parser.error('report exists')
    report=run(ROOT,args.baseline,args.fusion,args.work,args.output)
    with args.out.open('x',encoding='utf8') as stream:
        json.dump(report,stream,indent=2,sort_keys=True,allow_nan=False);stream.write('\n')
    print(json.dumps(report))
