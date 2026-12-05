#!/usr/bin/env python3
"""V9.9.3 workstream B (B1): retrain the candidate-conditioned Cross-Attention reranker.

Measured motivation (`data/audit/v9/v9.9.3/workstream-b-ranking-headroom.json`):
the shipped reranker is a *worse* discriminator (Banking77 top-1 0.6867) than the
bi-encoder score it is added to (0.7233), and weight tuning alone cannot fix the
ranking (retrospective frontier 0.6033 macro). The head was trained with a KL to an
E5 cosine distribution plus a listwise CE over batch-mined negatives -- supervision
that teaches it to imitate the bi-encoder rather than to separate confusable intents.

This script trains the same architecture (no artifact-format change) with a genuinely
different objective on *actually retrieved* shortlists:

  * candidates come from the runtime's own retrieval pool (banking77 / clinc150
    training intents), selected by the frozen encoder's centred cosine -- the hardest
    negatives the model itself would retrieve, not random batch siblings;
  * listwise cross-entropy over `[gold, hard negatives]`;
  * a pairwise margin loss on the hardest negatives, and
  * pair-applicability supervision on the same shortlist.

Only training pools are used. Calibration stays in `v9_8_calibrate_and_train.py`
(`cal`/`calibration` splits only), and no evaluation partition is touched.
The encoder backbone is frozen here on purpose: this isolates "can a better-trained
reranker separate confusable intents?" before B2 unfreezes the representation.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import v9_6_train_pytorch as v96  # noqa: E402
import v9_7_train_pytorch as v97  # noqa: E402
import v9_8_calibrate_and_train as v98  # noqa: E402

ROOT = v96.ROOT
CACHE = ROOT / "data" / "cache"
OUT_DIR = ROOT / "data" / "models" / "v9_9_3"
AUDIT = ROOT / "data" / "audit" / "v9" / "v9.9.3"

TRAIN_POOL_WEIGHTS = {
    "banking77_tr": 0.42,
    "clinc150_tr": 0.42,
    "v96_en_tr": 0.04,
    "v96_pt_tr": 0.04,
    "v96_comp_en_tr": 0.04,
    "v96_comp_pt_tr": 0.04,
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", default="models/frozen/v9.9.3/candidates/v9_9_3_candidate_seed104.alrsr1")
    ap.add_argument("--out", default="data/models/v9_9_3/v99_3_reranker_seed104.alrsr1")
    ap.add_argument("--audit-out", default="data/audit/v9/v9.9.3/workstream-b-reranker-train.json")
    ap.add_argument("--steps", type=int, default=500)
    ap.add_argument("--batch", type=int, default=32)
    ap.add_argument("--negatives", type=int, default=11)
    ap.add_argument("--lr", type=float, default=1.1e-3)
    ap.add_argument("--margin", type=float, default=0.7)
    ap.add_argument("--seed", type=int, default=104)
    ap.add_argument("--mode", choices=["reranker", "backbone", "episodic"], default="reranker")
    ap.add_argument("--backbone-lr", type=float, default=2.0e-4)
    ap.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    ap.add_argument("--precision", choices=["bf16", "fp32"], default="bf16")
    args = ap.parse_args()

    device = torch.device(
        "cuda" if (args.device == "auto" and torch.cuda.is_available())
        else ("cpu" if args.device == "auto" else args.device)
    )
    use_bf16 = args.precision == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()
    torch.set_num_threads(min(8, max(2, (os.cpu_count() or 8) // 2)))
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True

    torch.manual_seed(args.seed)
    np.random.seed(args.seed)
    rng = np.random.default_rng(args.seed)

    train_bundle = json.loads((CACHE / "v9_6_train_bundle_v2.json").read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(CACHE / "v9_6_train_e5_embs_v2.npy")
    sub_npz = np.load(CACHE / "v9_5_e5_subword_init.npz")
    all_texts = [k for k, _ in sorted(train_bundle["text_to_idx"].items(), key=lambda kv: kv[1])]

    tok_raw = v96.UnigramViterbiFast(CACHE / "v9_5_sp_vocab_24576.json")
    tok, hit, ms = v97.build_warm_tokenizer(tok_raw, all_texts)
    print(f"tokenizer pretok hit={hit} ms={ms}", flush=True)
    data_idx = v96.V96DataIndex(train_bundle, e5_embs, tok, device)

    base_path = ROOT / args.base
    out_path = ROOT / args.out
    audit_path = ROOT / args.audit_out
    if out_path.exists() or audit_path.exists():
        raise SystemExit("Refusing to overwrite an existing experiment; choose unique --out and --audit-out paths")
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT.mkdir(parents=True, exist_ok=True)

    net, cfg, _ = v98.load_alrsr1_into_net(base_path, sub_npz["emb_24576"].astype(np.float32), device)
    cfg.seed = args.seed
    cfg.steps = args.steps
    cfg.name = out_path.stem
    for p in net.parameters():
        p.requires_grad_(False)
    train_mods = [net.xa_proj, net.esim_lin, net.cross_hidden_lin, net.head_choice, net.head_pair_app]
    backbone_mods = [net.layers[-1], net.sent_proj, net.tok_proj, net.attn_pool] if args.mode == "backbone" else []
    if args.mode == "episodic":
        backbone_mods = [*net.layers, net.sent_proj, net.tok_proj, net.attn_pool]
    for mod in train_mods:
        for p in mod.parameters():
            p.requires_grad_(True)
    for mod in backbone_mods:
        for p in mod.parameters():
            p.requires_grad_(True)
    print(
        "trainable params:",
        sum(p.numel() for m in train_mods + backbone_mods for p in m.parameters()),
        flush=True,
    )

    pools = []
    for p in data_idx.pools:
        w = TRAIN_POOL_WEIGHTS.get(p["name"])
        if w is not None:
            pools.append((p, w))
    if not pools:
        raise SystemExit("no training pools available")
    pool_p = np.array([w for _, w in pools], dtype=np.float64)
    pool_p /= pool_p.sum()
    print("training pools:", [(p["name"], len(p["q_idx"])) for p, _ in pools], flush=True)
    # Each support is sampled only from the registered training intent pool.
    # Replacing static descriptions with other utterances reduces dependence on
    # memorized descriptions and exposes new query/candidate combinations.
    support_by_pool = {
        p["name"]: [p["q_idx"][p["g_idx"] == i] for i in range(len(p["prim_idx"]))]
        for p, _ in pools
    }
    support_episodes = 0
    support_replacements = 0

    t0 = time.perf_counter()
    st_x, st_sv, st_tv, st_mk = v98.precompute_stage1_cache(net, data_idx.ids, data_idx.lens_cpu)
    print(f"stage-1 cache ready in {time.perf_counter() - t0:.1f}s ({st_x.shape[0]} texts)", flush=True)

    anchor_mean = st_sv[:min(data_idx.n_orig, len(st_sv))].mean(0)
    if backbone_mods:
        # The original encoder outputs are a frozen anchor, not training labels.
        # Dynamic retrieval below uses the live encoder, not cached teacher scores.
        del st_x, st_tv, st_mk
    params = [p for m in train_mods + backbone_mods for p in m.parameters()]
    groups = [{"params": [p for m in train_mods for p in m.parameters()], "lr": args.lr}]
    if backbone_mods:
        groups.append({"params": [p for m in backbone_mods for p in m.parameters()], "lr": args.backbone_lr})
    opt = torch.optim.AdamW(groups, weight_decay=1e-3)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=max(1, args.steps), eta_min=8e-5)
    amp_dtype = torch.bfloat16 if use_bf16 else torch.float32
    k_sub = args.negatives + 1

    net.train()
    hist = []
    t_train = time.perf_counter()
    for step in range(args.steps):
        p_idx = int(rng.choice(len(pools), p=pool_p))
        p = pools[p_idx][0]
        pick = rng.integers(0, len(p["q_idx"]), size=args.batch)
        q_i = torch.from_numpy(p["q_idx"][pick]).to(device)
        g_i = torch.from_numpy(p["g_idx"][pick]).to(device)
        c_i = p["para_idx"] if (step % 3 == 1) else p["prim_idx"]
        if args.mode == "episodic" and step % 3 != 0:
            support_episodes += 1
            query_ids = set(int(i) for i in p["q_idx"][pick])
            candidate_ids = c_i.cpu().tolist()
            for col, examples in enumerate(support_by_pool[p["name"]]):
                eligible = [int(i) for i in examples if int(i) not in query_ids]
                if eligible:
                    candidate_ids[col] = int(rng.choice(eligible))
                    support_replacements += 1
            c_i = torch.tensor(candidate_ids, dtype=torch.long, device=device)

        if backbone_mods:
            opt.zero_grad(set_to_none=True)
            all_idx = torch.cat([q_i, c_i])
            ids = data_idx.ids[all_idx]
            lengths = data_idx.lens[all_idx]
            with torch.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_bf16):
                sv, tv, xv, mk = net.encode_batch(ids, lengths)
                b = len(q_i)
                q_sv, c_sv = sv[:b].float(), sv[b:].float()
                q_norm = F.normalize(q_sv - anchor_mean, dim=-1)
                c_norm = F.normalize(c_sv - anchor_mean, dim=-1)
                retrieval = q_norm @ c_norm.T
                l_retrieval = F.cross_entropy(retrieval * 24.0, g_i, label_smoothing=0.02)
                with torch.no_grad():
                    mine = retrieval.detach().clone()
                    mine[torch.arange(b, device=device), g_i] = -99.0
                    n_neg = min(k_sub - 1, mine.shape[1] - 1)
                    sub = torch.cat([g_i[:, None], mine.topk(n_neg, dim=-1).indices], dim=1)
                k = sub.shape[1]
                cols = sub.reshape(-1) + b
                qcols = torch.arange(b, device=device).repeat_interleave(k)
                ch_log, pa_log, _, _ = net.cross_attend_batch(xv[qcols], mk[qcols], xv[cols], mk[cols], hc_drop=0.10)
                ch = ch_log.view(b, k).float()
                pa = pa_log.view(b, k).float()
                m1, m2 = v96.maxsim_matrix(tv[qcols], mk[qcols], tv[cols], mk[cols])
                maxsim = ((m1 + m2) * 0.5).view(b, k).float()
                target = torch.zeros(b, dtype=torch.long, device=device)
                l_ce = F.cross_entropy(ch, target, label_smoothing=0.02)
                l_margin = F.relu(args.margin - (ch[:, :1] - ch[:, 1:])).mean()
                l_ms = F.cross_entropy(maxsim * 14.0, target)
                pa_target = torch.zeros_like(pa)
                pa_target[:, 0] = 0.97
                l_pa = F.binary_cross_entropy_with_logits(pa, pa_target)
                l_anchor = (1.0 - (sv.float() * st_sv[all_idx]).sum(-1)).mean()
                anchor_weight = 4.0 if args.mode == "episodic" else 1.5
                loss = l_retrieval + 0.6 * l_ce + 0.3 * l_margin + 0.3 * l_ms + 0.35 * l_pa + anchor_weight * l_anchor
            if not torch.isfinite(loss):
                raise RuntimeError(f"non-finite backbone loss at step {step + 1}")
            loss.backward()
            torch.nn.utils.clip_grad_norm_(params, 1.0, error_if_nonfinite=True)
            opt.step()
            sched.step()
            if (step + 1) % 50 == 0 or step == args.steps - 1:
                hist.append({"step": step + 1, "loss": round(loss.item(), 4), "retrieval": round(l_retrieval.item(), 4), "ce": round(l_ce.item(), 4), "anchor": round(l_anchor.item(), 4)})
                print(f"  step={step + 1}/{args.steps} loss={loss.item():.3f} retrieval={l_retrieval.item():.3f} rerank={l_ce.item():.3f}", flush=True)
            continue

        with torch.no_grad():
            cos = (data_idx.e5_cent_norm[q_i] @ data_idx.e5_cent_norm[c_i].t()).float()
            cos[torch.arange(args.batch, device=device), g_i] = -99.0
            n_neg = min(k_sub - 1, cos.shape[1] - 1)
            hard = torch.topk(cos, k=n_neg, dim=-1).indices
            sub = torch.cat([g_i.unsqueeze(1), hard], dim=1)
            # Pool-local candidate columns are NOT global text-cache indices.
            # Gather the actual primary/paraphrase texts before reading the encoder cache.
            sub_flat = c_i[sub].reshape(-1)
            e5_pair = (data_idx.e5_cent_norm[q_i].unsqueeze(1) * data_idx.e5_cent_norm[c_i][sub]).sum(-1)
        actual_k = n_neg + 1

        q_x = st_x[q_i]
        q_m = st_mk[q_i]
        q_sv = st_sv[q_i]
        e5_pair = e5_pair.detach()

        opt.zero_grad(set_to_none=True)
        with torch.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_bf16):
            qxv = net.xa_proj(q_x.float()) * q_m.float().unsqueeze(-1)
            cxv_all = net.xa_proj(st_x[sub_flat].float()) * st_mk[sub_flat].float().unsqueeze(-1)
            b = args.batch
            ch_log, pa_log, _, _ = net.cross_attend_batch(
                qxv.unsqueeze(1).expand(-1, actual_k, -1, -1).reshape(b * actual_k, q_x.shape[1], -1),
                q_m.unsqueeze(1).expand(-1, actual_k, -1).reshape(b * actual_k, q_x.shape[1]),
                cxv_all,
                st_mk[sub_flat],
                hc_drop=0.10,
            )
            ch = ch_log.view(b, actual_k).float()
            pa = pa_log.view(b, actual_k).float()

            # 1. Listwise CE over the actually retrieved shortlist (gold at index 0).
            l_ce = F.cross_entropy(ch, torch.zeros(b, dtype=torch.long, device=device), label_smoothing=0.04)
            # 2. Pairwise margin on the hardest negatives, so separation is not just a softmax artefact.
            gold_col = ch[:, 0:1]
            l_margin = F.relu(args.margin - (gold_col - ch[:, 1:])).mean()
            # 3. Keep the reranker's ordering consistent with the frozen encoder where it is right,
            #    but only softly (temperature 0.25): the CE term dominates.
            l_soft = F.kl_div(
                F.log_softmax(ch, dim=-1),
                F.softmax(e5_pair / 0.25, dim=-1),
                reduction="batchmean",
            )
            # 4. Pair applicability on the same shortlist.
            pa_tgt = torch.zeros_like(pa)
            pa_tgt[:, 0] = 0.97
            l_pa = F.binary_cross_entropy_with_logits(pa, pa_tgt, weight=torch.where(pa_tgt > 0.5, 0.9, 1.5))
            loss = 1.0 * l_ce + 0.55 * l_margin + 0.15 * l_soft + 0.35 * l_pa

        if not torch.isfinite(loss):
            raise RuntimeError(f"non-finite reranker loss at step {step + 1}")
        loss.backward()
        torch.nn.utils.clip_grad_norm_([p for m in train_mods for p in m.parameters()], 1.0, error_if_nonfinite=True)
        opt.step()
        sched.step()
        if (step + 1) % 50 == 0 or step == args.steps - 1:
            hist.append(
                {
                    "step": step + 1,
                    "loss": round(float(loss.item()), 4),
                    "ce": round(float(l_ce.item()), 4),
                    "margin": round(float(l_margin.item()), 4),
                    "pair_app": round(float(l_pa.item()), 4),
                }
            )
            print(
                f"  step={step + 1}/{args.steps} loss={loss.item():.3f} ce={l_ce.item():.3f} "
                f"margin={l_margin.item():.3f} pa={l_pa.item():.3f}",
                flush=True,
            )
    train_s = time.perf_counter() - t_train
    peak_vram = (torch.cuda.max_memory_allocated(device) / (1024 * 1024)) if device.type == "cuda" else 0.0
    if backbone_mods:
        del st_sv
    else:
        del st_x, st_sv, st_tv, st_mk
    if device.type == "cuda":
        torch.cuda.empty_cache()

    qnet = v96.AlrV96Net(cfg, sub_npz["emb_24576"].astype(np.float32)).to(device)
    v96.apply_quantized_weights_copy(net, qnet)
    t_cal = time.perf_counter()
    cal_res = v98.calibrate_v98_joint_disjoint(
        qnet,
        tok,
        cfg,
        data_idx.texts,
        cal_bundle,
        device,
        max_mfar_target=0.055,
        rank_w3_grid=(0.45, 0.65, 0.90, 1.15, 2.0, 4.0),
    )
    cal_s = time.perf_counter() - t_cal
    f_bytes, cal_sum = v96.export_model_alrsr1(qnet, tok, cfg, cal_res, out_path, train_pairs=len(data_idx.texts))

    summary = {
        "schema": 1,
        "round": "v9.9.3",
        "workstream": "B3_episodic_support" if args.mode == "episodic" else ("B2_partial_backbone" if backbone_mods else "B1_reranker_retraining"),
        "base_artifact": args.base,
        "base_sha256": sha256_file(base_path),
        "artifact": args.out,
        "artifact_sha256": sha256_file(out_path),
        "artifact_bytes": f_bytes,
        "trainable_modules": [m.__class__.__name__ for m in train_mods + backbone_mods],
        "trainable_params": int(sum(p.numel() for p in params)),
        "steps": args.steps,
        "batch": args.batch,
        "shortlist": k_sub,
        "objective": {"retrieval_ce": 1.0, "listwise_ce": 0.6, "pairwise_margin": 0.3, "maxsim_ce": 0.3, "pair_app_bce": 0.35, "frozen_embedding_anchor": 4.0 if args.mode == "episodic" else 1.5, "backbone_lr": args.backbone_lr} if backbone_mods else {
            "listwise_ce": 1.0,
            "pairwise_margin": 0.55,
            "margin_value": args.margin,
            "e5_soft_kl": 0.15,
            "pair_app_bce": 0.35,
        },
        "train_pools": {p["name"]: len(p["q_idx"]) for p, _ in pools},
        "device": torch.cuda.get_device_name(device) if device.type == "cuda" else "CPU",
        "bf16": use_bf16,
        "train_seconds": round(train_s, 2),
        "calibrate_seconds": round(cal_s, 2),
        "peak_vram_mib": round(peak_vram, 2),
        "loss_history": hist,
        "cal_summary": cal_sum,
        "calibrated_rank_weights": cal_res["choice_gate"]["rank_weights"],
        "calibrated_rerank_top_k": cal_res["choice_gate"]["rerank_top_k"],
    }
    summary["candidate_index_mapping"] = "pool_local_to_global_text_cache"
    summary["seed"] = args.seed
    summary["support_episodes"] = support_episodes
    summary["support_replacements"] = support_replacements
    audit_path.parent.mkdir(parents=True, exist_ok=True)
    audit_path.write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print(json.dumps({k: summary[k] for k in ("artifact_sha256", "train_seconds", "calibrated_rank_weights", "cal_summary")}, indent=2))
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
