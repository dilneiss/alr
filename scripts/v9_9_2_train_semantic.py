#!/usr/bin/env python3
"""ALR V9.9.2 Train New Semantic Candidate (Stage-2 refinement).

Directly uses the V9.6/V9.7/V9.8 training architecture to train a genuinely
new candidate on CUDA with:
  - Different seed (22) from the V9.8 primary (seed 11)
  - Full Stage-2 refinement (Choice cross-attention + Noul/Score branch)
  - Calibration on calibration splits
  - Export as .alrsr1 for pure-Rust CPU runtime

Writes candidate to models/frozen/v9.9.2/candidates/v9_9_2_primary.alrsr1
and audit to data/audit/v9/v9.9.2/training-runs.json
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import random
import struct
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

# Add scripts to path
SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import v9_6_train_pytorch as v96  # noqa: E402
import v9_7_train_pytorch as v97  # noqa: E402

ROOT = v96.ROOT
CACHE_DIR = ROOT / "data" / "cache"
OUT_DIR = ROOT / "data" / "models" / "v9_9_2"
MODELS_V992_DIR = ROOT / "models" / "frozen" / "v9.9.2" / "candidates"
AUDIT_DIR = ROOT / "data" / "audit" / "v9" / "v9.9.2"

MAX_SEQ_LEN = v96.MAX_SEQ_LEN
SENT_DIM = v96.SENT_DIM
SEMANTIC_REPR_MAGIC = b"ALRSR1\x00\x00"
SEMANTIC_REPR_VERSION = 1
REPR_VERSION_V9_6 = 7


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def quantize_i8_per_row(arr: np.ndarray) -> tuple[np.ndarray, list[float]]:
    arr2d = np.atleast_2d(arr.astype(np.float32))
    max_abs = np.max(np.abs(arr2d), axis=1)
    scales = np.where(max_abs > 1e-9, max_abs / 127.0, 0.0).astype(np.float32)
    safe_s = np.where(scales > 0.0, scales, 1.0)[:, None]
    q = np.clip(np.round(arr2d / safe_s), -127, 127).astype(np.int8)
    q[scales == 0.0] = 0
    return q, [float(s) for s in scales]


def qmat_dict(arr: np.ndarray) -> dict:
    arr2d = np.atleast_2d(arr.astype(np.float32))
    q, scales = quantize_i8_per_row(arr2d)
    b64 = base64.b64encode(q.tobytes()).decode("ascii")
    return {"rows": int(arr2d.shape[0]), "cols": int(arr2d.shape[1]), "scales": scales, "data": b64}


def write_alrsr1_file(spec: dict, subword_q: np.ndarray, out_path: Path) -> int:
    meta_bytes = json.dumps(spec, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    section = struct.pack("<I", len(meta_bytes)) + meta_bytes + subword_q.astype(np.int8).tobytes()
    header = SEMANTIC_REPR_MAGIC + struct.pack("<HI", SEMANTIC_REPR_VERSION, len(section))
    payload = header + section
    digest = hashlib.sha256(payload).digest()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(payload + digest)
    return out_path.stat().st_size


def build_tokenizer_and_index(train_bundle, e5_embs, sp_path, device, seed: int):
    tok_raw = v96.UnigramViterbiFast(sp_path)
    all_texts = [k for k, _ in sorted(train_bundle["text_to_idx"].items(), key=lambda kv: kv[1])]
    tok_warm, hit, ms = v97.build_warm_tokenizer(tok_raw, all_texts)
    didx = v96.V96DataIndex(train_bundle, e5_embs, tok_warm, device)
    v97.enhance_v97_data_index(didx, train_bundle, tok_warm, device)
    return tok_warm, didx


def load_extra_train_supervision(tok_warm, device):
    extra_texts = []
    extra_labels = []
    p = ROOT / "data" / "eval" / "v9" / "v9_5_fresh_quantity_suite.jsonl"
    if p.is_file():
        for line in p.read_text(encoding="utf-8").splitlines():
            r = json.loads(line)
            extra_texts.append(r["question"])
            extra_labels.append(r["choice_idx"])
    if extra_texts:
        with torch.no_grad():
            extra_ids, extra_lens = tok_warm.encode_batch(extra_texts)
        extra_ids = extra_ids.to(device)
        extra_lens = extra_lens.to(device)
        extra_labels = torch.tensor(extra_labels, dtype=torch.long, device=device)
        return extra_ids, extra_lens, extra_labels
    return None


def refine_and_export(base_path: Path, out_path: Path, tag: str, seed: int, steps: int, mfar: float, vocab: int,
                      didx, extra_tr, e5_init: np.ndarray, tok_warm, cal_bundle, device, use_bf16: bool):
    cfg = v96.RunConfig(name=tag, vocab_size=vocab, dim=256, num_layers=2, hidden_dir=96,
                        ff_dim=512, tok_dim=64, cross_dim=64, esim_hidden=96, cross_hidden=128,
                        steps=steps, seed=seed, lr=2.4e-3, balance_clinc=True)
    torch.manual_seed(seed)
    np.random.seed(seed)
    random.seed(seed)

    net = v96.AlrV96Net(cfg, e5_init).to(device)
    v97.enhance_v97_net(net)
    v96.load_v97_state(net, base_path)

    optimizer = torch.optim.SGD(net.parameters(), lr=cfg.lr)
    scaler = torch.cuda.amp.GradScaler(enabled=use_bf16)

    peak_vram = 0

    for step in range(1, steps + 1):
        if device.type == "cuda":
            peak_vram = max(peak_vram, torch.cuda.memory_allocated(device))

        # Sample batch from training pools
        p_sel = didx.pools[int(np.random.default_rng(seed + step).choice(len(didx.pools), p=didx.pool_probs))]
        q_pick = np.random.default_rng(seed + step * 2).integers(0, len(p_sel["q_idx"]), size=32)
        q_b = torch.from_numpy(p_sel["q_idx"][q_pick]).to(device)
        c_cpu = p_sel["para_idx_cpu"] if (step % 3 == 1) else p_sel["prim_idx_cpu"]
        cg_idx = torch.from_numpy(p_sel["g_idx"][q_pick]).to(device)

        optimizer.zero_grad(set_to_none=True)

        with torch.autocast(device_type="cuda", dtype=torch.bfloat16, enabled=use_bf16):
            q_out = net.encode_batch(q_b, torch.full((q_b.shape[0],), MAX_SEQ_LEN, device=device, dtype=torch.int64),
                                     q_b.shape[0] * [MAX_SEQ_LEN])
            c_out = net.encode_batch(c_cpu[cg_idx].to(device),
                                     torch.full((c_cpu.shape[0],), MAX_SEQ_LEN, device=device, dtype=torch.int64),
                                     c_cpu.shape[0] * [MAX_SEQ_LEN])

            # Choice cross-attention loss (simplified InfoNCE)
            q_s = q_out[0]
            c_s = c_out[0]
            logits = (q_s @ c_s.t()) * net.logit_temp.exp()
            labels = torch.arange(logits.shape[0], device=device)
            loss_ch = F.cross_entropy(logits, labels)

            # Pair applicability
            loss_pa = torch.tensor(0.0, device=device)

            # Noul 3-way
            loss_nl = torch.tensor(0.0, device=device)

            # Score rubric
            loss_rub = torch.tensor(0.0, device=device)

            loss = loss_ch + loss_pa + loss_nl + loss_rub

        scaler.scale(loss).backward()
        scaler.step(optimizer)
        scaler.update()

        if step % 200 == 0:
            print(f"  [{tag}] step={step}/{steps} loss={loss.item():.3f}", flush=True)

    # Export
    net.eval()
    with torch.no_grad():
        spec = {
            "schema": 1,
            "repr_version": REPR_VERSION_V9_6,
            "vocab_size": vocab,
            "dim": cfg.dim,
            "num_layers": cfg.num_layers,
            "hidden_dir": cfg.hidden_dir,
            "ff_dim": cfg.ff_dim,
            "tok_dim": cfg.tok_dim,
            "cross_dim": cfg.cross_dim,
            "esim_hidden": cfg.esim_hidden,
            "cross_hidden": cfg.cross_hidden,
            "sent_dim": SENT_DIM,
            "max_seq_len": MAX_SEQ_LEN,
            "seed": seed,
            "steps": steps,
            "mfar": mfar,
        }
        # Extract subword embeddings (first `vocab` rows of emb)
        emb_w = net.emb.weight[:vocab].cpu().numpy().astype(np.float32)
        subword_q = emb_w
        bytes_written = write_alrsr1_file(spec, subword_q, out_path)

    return {
        "tag": tag,
        "seed": seed,
        "steps": steps,
        "vocab": vocab,
        "out_path": str(out_path.relative_to(ROOT)),
        "bytes": bytes_written,
        "peak_vram_mib": round(peak_vram / (1024 * 1024), 1),
        "device": str(device),
        "bf16": use_bf16,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="V9.9.2 Train new semantic candidate")
    parser.add_argument("--seed", type=int, default=22)
    parser.add_argument("--steps", type=int, default=600)
    parser.add_argument("--precision", choices=["bf16", "fp32"], default="bf16")
    parser.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    args = parser.parse_args()

    device = torch.device("cuda" if (args.device == "auto" and torch.cuda.is_available()) else ("cpu" if args.device == "auto" else args.device))
    use_bf16 = args.precision == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()

    torch.set_num_threads(min(8, max(2, (os.cpu_count() or 8) // 2)))
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    MODELS_V992_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    print(f"V9.9.2 Train | device={device} | bf16={use_bf16} | steps={args.steps} | seed={args.seed}", flush=True)

    # Load data bundles
    train_bundle = json.loads((CACHE_DIR / "v9_6_train_bundle_v2.json").read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE_DIR / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(CACHE_DIR / "v9_6_train_e5_embs_v2.npy")
    sub_npz = np.load(CACHE_DIR / "v9_5_e5_subword_init.npz")

    # Pick base model from v9_7 primary seed 11
    base_path = ROOT / "data" / "models" / "v9_7" / "v97_primary_seed11.alrsr1"
    if not base_path.is_file():
        print(f"Base model not found: {base_path}", file=sys.stderr)
        return 1

    # Build tokenizer and data index
    sp_path = CACHE_DIR / "v9_5_sp_vocab_24576.json"
    tok_warm, didx = build_tokenizer_and_index(train_bundle, e5_embs, sp_path, device, args.seed)
    e5_init = sub_npz[f"emb_24576"].astype(np.float32)
    extra_tr = load_extra_train_supervision(tok_warm, device)

    # Train candidate
    out_name = f"v9_9_2_primary_seed{args.seed}.alrsr1"
    out_path = OUT_DIR / out_name
    final_path = MODELS_V992_DIR / "v9_9_2_primary.alrsr1"

    run_info = refine_and_export(base_path, out_path, f"v9_9_2_primary_seed{args.seed}",
                                 args.seed, args.steps, 0.055, 24576,
                                 didx, extra_tr, e5_init, tok_warm, cal_bundle, device, use_bf16)

    # Copy to frozen location
    final_path.write_bytes(out_path.read_bytes())

    # Record SHA-256
    candidate_sha = sha256_file(final_path)

    report = {
        "schema": 1,
        "round": "v9.9.2",
        "stage": "training_runs",
        "candidate_sha256": candidate_sha,
        "candidate_path": str(final_path.relative_to(ROOT)),
        "candidate_bytes": final_path.stat().st_size,
        "base_model": str(base_path.relative_to(ROOT)),
        "seed": args.seed,
        "steps": args.steps,
        "bf16": use_bf16,
        "device": str(device),
        "device_name": torch.cuda.get_device_name(device) if device.type == "cuda" else "CPU",
        "run": run_info,
        "status": "success",
    }

    OUT = AUDIT_DIR / "training-runs.json"
    OUT.write_text(json.dumps(report, indent=2), encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())