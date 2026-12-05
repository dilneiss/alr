#!/usr/bin/env python3
"""Isolated larger-representation experiment, using only registered train/cal data."""

import argparse
import hashlib
import json
import os
import time
from pathlib import Path

import numpy as np
import torch
import v9_6_train_pytorch as v96
import v9_7_train_pytorch as v97


def sha256(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for block in iter(lambda: f.read(1024 * 1024), b''):
            h.update(block)
    return h.hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--steps', type=int, default=1400)
    parser.add_argument('--seed', type=int, default=104)
    parser.add_argument('--device', choices=['auto', 'cuda', 'cpu'], default='auto')
    args = parser.parse_args()
    if args.steps < 300:
        parser.error('At least 300 steps required for two-stage training')
    root = v96.ROOT
    cache = root / 'data/cache'
    name = f'v99_3_capacity384x3_s{args.steps}_seed{args.seed}'
    out = root / 'data/models/v9_9_3' / f'{name}.alrsr1'
    audit = root / 'data/audit/v9/v9.9.3' / f'{name}.json'
    if out.exists() or audit.exists():
        raise SystemExit('Experiment already exists; refusing overwrite')
    device = torch.device(('cuda' if torch.cuda.is_available() else 'cpu') if args.device == 'auto' else args.device)
    use_bf16 = device.type == 'cuda' and torch.cuda.is_bf16_supported()
    torch.set_num_threads(min(8, max(2, (os.cpu_count() or 8) // 2)))
    if device.type == 'cuda':
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True
    inputs = [cache / n for n in ['v9_6_train_bundle_v2.json', 'v9_6_cal_bundle.json', 'v9_6_train_e5_embs_v2.npy', 'v9_5_e5_subword_init.npz', 'v9_5_sp_vocab_24576.json', 'v9_6_e5_l12_pieces_24576.npy']]
    train, cal, embeddings, subwords, vocab, l12 = inputs
    bundle = json.loads(train.read_text(encoding='utf-8'))
    cal_bundle = json.loads(cal.read_text(encoding='utf-8'))
    texts = [k for k, _ in sorted(bundle['text_to_idx'].items(), key=lambda kv: kv[1])]
    tok, hit, ms = v97.build_warm_tokenizer(v96.UnigramViterbiFast(vocab), texts)
    idx = v96.V96DataIndex(bundle, np.load(embeddings), tok, device)
    v97.enhance_v97_data_index(idx, bundle, tok, device)
    cfg = v96.RunConfig(name=name, vocab_size=24576, dim=384, num_layers=3,
                         hidden_dir=128, ff_dim=768, tok_dim=96, cross_dim=96,
                         esim_hidden=128, cross_hidden=192, steps=args.steps,
                         seed=args.seed, two_stage=True, use_v96_ext=True,
                         balance_clinc=True, w_e5_rel=3.2, w_emb_anchor=0.02,
                         w_pair_app=0.55, w_noul=2.25, w_score=1.40)
    out.parent.mkdir(parents=True, exist_ok=True)
    audit.parent.mkdir(parents=True, exist_ok=True)
    print(f'{name}: {device}, bf16={use_bf16}, texts={len(texts)}', flush=True)
    start = time.perf_counter()
    result = v97.train_v97_single(cfg, 0.065, idx, np.load(subwords)['emb_24576'].astype(np.float32), tok,
                                  cal_bundle, device, use_bf16, out, np.load(l12) if l12.exists() else None)
    result.update({'artifact_sha256': sha256(out), 'input_sha256': {str(p.relative_to(root)).replace('\\', '/'): sha256(p) for p in inputs if p.exists()},
                   'device': str(device), 'bf16': use_bf16, 'elapsed_seconds': time.perf_counter() - start,
                   'tokenizer_cache_hit': hit, 'tokenizer_load_ms': ms, 'status': 'DIAGNOSTIC_ONLY'})
    audit.write_text(json.dumps(result, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(result), flush=True)
    return 1 if result.get('nan_steps', 0) else 0


if __name__ == '__main__':
    raise SystemExit(main())
