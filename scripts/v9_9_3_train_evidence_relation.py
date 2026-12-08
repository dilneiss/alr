#!/usr/bin/env python3
"""Offline, candidate-isolated evidence-relation experiment for V9.9.3.

Learn entailment, neutrality and contradiction from registered Noul training
records. Replay Score/STS pairs to preserve the shared branch's ordinal signal.
No Decisions regression labels, calibration labels or protected partitions are
used to fit weights. Export only named Noul tensors; all other serialized
weights and operating points stay identical to the frozen candidate.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import struct
import time
from collections import Counter
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

import v9_6_train_pytorch as v96
import v9_7_train_pytorch as v97
import v9_8_calibrate_and_train as v98
from v9_9_3_relation_sampling import sample_class, sampled_sources

ROOT = v96.ROOT
CACHE = ROOT / "data/cache"
LABELS = {"ENTAILMENT": 0, "NEUTRAL": 1, "CONTRADICTION": 2}


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", default="models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1")
    ap.add_argument("--out", required=True)
    ap.add_argument("--audit-out", required=True)
    ap.add_argument("--steps", type=int, default=400)
    ap.add_argument("--batch-per-class", type=int, default=32)
    ap.add_argument("--seed", type=int, default=104)
    ap.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    ap.add_argument("--max-flip-fraction", type=float, default=None,
                    help="Optional experimental cap on synthetic flip draws per class")
    args = ap.parse_args()
    if args.steps < 1 or args.batch_per_class < 1:
        raise ValueError("Positive steps and batch size required")
    if args.max_flip_fraction is not None and not 0 <= args.max_flip_fraction <= 1:
        raise ValueError("Invalid flip fraction")
    base, out, audit = (ROOT / args.base, ROOT / args.out, ROOT / args.audit_out)
    if out.exists() or audit.exists():
        raise ValueError("Experiment already exists")
    device = torch.device("cuda" if args.device == "auto" and torch.cuda.is_available()
                          else "cpu" if args.device == "auto" else args.device)
    if device.type == "cuda" and not torch.cuda.is_available():
        raise RuntimeError("Requested CUDA is unavailable")
    torch.set_num_threads(min(8, max(1, (os.cpu_count() or 2) // 2)))
    torch.manual_seed(args.seed)
    rng = np.random.default_rng(args.seed)
    bundle_path = CACHE / "v9_6_train_bundle_v2.json"
    bundle = json.loads(bundle_path.read_text(encoding="utf-8"))
    emb_path = CACHE / "v9_6_train_e5_embs_v2.npy"
    e5 = np.load(emb_path)
    init = np.load(CACHE / "v9_5_e5_subword_init.npz")["emb_24576"].astype(np.float32)
    all_texts = [k for k, _ in sorted(bundle["text_to_idx"].items(), key=lambda kv: kv[1])]
    tok, _, _ = v97.build_warm_tokenizer(v96.UnigramViterbiFast(CACHE / "v9_5_sp_vocab_24576.json"), all_texts)
    idx = v96.V96DataIndex(bundle, e5, tok, device)
    net, _, _ = v98.load_alrsr1_into_net(base, init, device)
    for p in net.parameters():
        p.requires_grad_(False)
    mods = [net.noul_xa_proj, net.noul_esim_lin, net.noul_cross_hidden_lin, net.head_nli]
    if any(m is None for m in mods):
        raise ValueError("Candidate lacks the disentangled Noul branch")
    for m in mods:
        for p in m.parameters():
            p.requires_grad_(True)
    params = [p for m in mods for p in m.parameters()]
    x, sent, tv, mask = v98.precompute_stage1_cache(net, idx.ids, idx.lens_cpu)
    del sent, tv
    # Explicit labels from the train bundle. No synthetic label from lexical overlap.
    by_class = [[], [], []]
    by_class_source = [[], [], []]
    seen = set()
    sources = Counter()
    for row in bundle["noul_train"]:
        label = LABELS.get(row.get("gold_relation"))
        a, b = idx.t2i.get(row["state"]), idx.t2i.get(row["proposition"])
        if label is None or a is None or b is None or (a, b, label) in seen:
            continue
        seen.add((a, b, label))
        by_class[label].append((a, b, label))
        source = str(row.get("source", "unknown"))
        by_class_source[label].append(source)
        sources[source] += 1
    if any(not group for group in by_class):
        raise ValueError("Missing relation class")
    arrays = [np.asarray(group, dtype=np.int64) for group in by_class]
    # Preserve the previous scorer's signal on legitimate rubric/STS training
    # pairs, since Score and Noul share the cross-attention representation.
    replay = [(int(q), int(lv)) for q, lvs, _, _ in idx.score_groups for lv in lvs]
    replay.extend(zip(idx.sts_a.tolist(), idx.sts_b.tolist()))
    replay = np.asarray(sorted(set(replay)), dtype=np.int64)
    if not len(replay):
        raise ValueError("Missing Score replay supervision")

    def infer(a, b):
        ax = net.noul_xa_proj(x[a].float()) * mask[a].float().unsqueeze(-1)
        bx = net.noul_xa_proj(x[b].float()) * mask[b].float().unsqueeze(-1)
        _, _, nli, score = net.cross_attend_batch(ax, mask[a], bx, mask[b], use_noul_branch=True)
        return nli.float(), score.float()

    net.eval()
    replay_nli, replay_score = [], []
    with torch.no_grad():
        for chunk in np.array_split(replay, max(1, (len(replay) + 127) // 128)):
            a, b = torch.from_numpy(chunk).to(device).T
            n, s = infer(a, b)
            replay_nli.append(torch.softmax(n, dim=-1))
            replay_score.append(s)
    replay_nli = torch.cat(replay_nli)
    replay_score = torch.cat(replay_score)
    opt = torch.optim.AdamW(params, lr=3e-4, weight_decay=1e-3)
    schedule = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=args.steps, eta_min=3e-5)
    use_bf16 = device.type == "cuda" and torch.cuda.is_bf16_supported()
    if device.type == "cuda":
        torch.cuda.reset_peak_memory_stats(device)
    net.train()
    hist = []
    draws_by_class = [Counter(), Counter(), Counter()]
    started = time.perf_counter()
    for step in range(args.steps):
        indices = [sample_class(rng, src, args.batch_per_class, args.max_flip_fraction)
                   for src in by_class_source]
        sample = np.concatenate([g[i] for g, i in zip(arrays, indices)])
        for counts, src, i in zip(draws_by_class, by_class_source, indices):
            counts.update(sampled_sources(src, i))
        a, b, y = torch.from_numpy(sample).to(device).T
        replay_idx = rng.integers(0, len(replay), 48)
        ra, rb = torch.from_numpy(replay[replay_idx]).to(device).T
        ri = torch.from_numpy(replay_idx).to(device)
        opt.zero_grad(set_to_none=True)
        with torch.autocast(device_type=device.type, dtype=torch.bfloat16, enabled=use_bf16):
            logits, _ = infer(a, b)
            nli_rep, score_rep = infer(ra, rb)
            relation_loss = F.cross_entropy(logits, y, label_smoothing=0.025)
            score_loss = F.smooth_l1_loss(score_rep, replay_score[ri])
            replay_loss = F.kl_div(F.log_softmax(nli_rep, dim=-1), replay_nli[ri], reduction="batchmean")
            loss = relation_loss + 0.5 * score_loss + 0.2 * replay_loss
        if not torch.isfinite(loss):
            raise RuntimeError("Non-finite relation loss")
        loss.backward()
        torch.nn.utils.clip_grad_norm_(params, 1.0, error_if_nonfinite=True)
        opt.step()
        schedule.step()
        if (step + 1) % 50 == 0 or step + 1 == args.steps:
            hist.append({"step": step + 1, "loss": loss.item(), "relation_ce": relation_loss.item(), "score_anchor": score_loss.item()})
            print(f"step={step+1}/{args.steps} relation_ce={relation_loss.item():.4f} score_anchor={score_loss.item():.4f}", flush=True)
    if device.type == "cuda":
        torch.cuda.synchronize()
    elapsed = time.perf_counter() - started
    # Preserve every non-Noul tensor exactly as serialized in the frozen model.
    raw = base.read_bytes()
    if hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError("Base checksum mismatch")
    meta_len = struct.unpack("<I", raw[14:18])[0]
    spec = json.loads(raw[18:18 + meta_len])
    subwords = np.frombuffer(raw[18 + meta_len:-32], dtype=np.int8)
    v = spec["v95"]
    v["w_nli"] = net.head_nli.weight.detach().cpu().float().tolist()
    v["b_nli"] = net.head_nli.bias.detach().cpu().float().tolist()
    nc = v["v96"]["noul_cross"]
    for module, wname, bname in (
        (net.noul_xa_proj, "xa_proj", "xa_bias"),
        (net.noul_esim_lin, "esim_w", "esim_b"),
        (net.noul_cross_hidden_lin, "cross_hidden_w", "cross_hidden_b"),
    ):
        nc[wname] = v96.qmat_dict(module.weight.detach().cpu().float().numpy())
        nc[bname] = module.bias.detach().cpu().float().tolist()
    spec["provenance"]["seed"] = args.seed
    spec["provenance"]["epochs"] = args.steps
    spec["provenance"]["trained_on"] = "v9_9_3_relation_supervision_with_score_replay"
    v["model_tag"] = f"v99_3_evidence_relation_seed{args.seed}"
    if args.max_flip_fraction is not None:
        v["model_tag"] += f"_flip_cap_{args.max_flip_fraction:g}"
    size = v96.write_alrsr1_file(spec, subwords, out)
    result = {"schema": 1, "round": "v9.9.3", "stage": "research_only",
              "base_sha256": digest(base), "artifact": args.out, "artifact_sha256": digest(out),
              "artifact_bytes": size, "seed": args.seed, "steps": args.steps,
              "training_bundle_sha256": digest(bundle_path), "teacher_embeddings_sha256": digest(emb_path),
              "class_counts": dict(zip(LABELS, map(len, arrays))), "sources": dict(sources),
              "max_flip_fraction": args.max_flip_fraction,
              "sampled_sources_by_class": dict(zip(LABELS, map(dict, draws_by_class))),
              "sampling_script_sha256": digest(Path(__file__).with_name("v9_9_3_relation_sampling.py")),
              "replay_pairs": len(replay), "trainable_params": sum(p.numel() for p in params),
              "precision": "bf16" if use_bf16 else "fp32", "device": device.type,
              "training_seconds": elapsed,
              "peak_allocated_vram_mib": torch.cuda.max_memory_allocated(device) / 2**20 if device.type == "cuda" else None,
              "unchanged_operating_points": True, "loss_history": hist}
    audit.parent.mkdir(parents=True, exist_ok=True)
    audit.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: result[k] for k in ("artifact_sha256", "class_counts", "training_seconds", "replay_pairs")}), flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
