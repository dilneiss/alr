#!/usr/bin/env python3
"""
ALR V9.8 Offline GPU Cached-Projection Refinement & Conformal Multi-Domain Calibrator (`ALRSR1`).

Strictly obeys AGENTS.md §3.1 (CPU/GPU boundary):
- Executes exclusively offline on local CUDA (`bf16` + TF32) or CPU fallback.
- Freezes the complete Stage-1 encoder backbone (`emb`, `pos_emb`, `conv`, `BiGRU layers`,
  `attn_pool`, `sent_proj`, `tok_proj`) and precomputes hidden token states `[N, L, d]`,
  `sent_vec [N, 384]`, and `tok_vecs [N, L, td]` ONCE (~2s), eliminating all recurrent
  overhead during Stage-2 optimization (~10s for 600 BF16 steps) and preserving top-K recall.
- Refines ONLY Stage-2 Choice cross-attention (`xa_proj`, `esim_lin`, `cross_hidden_lin`,
  `head_choice`, `head_pair_app`) and the disentangled Noul/Score branch (`noul_xa_proj`,
  `noul_esim_lin`, `noul_cross_hidden_lin`, `head_nli`, `head_score`) on `train` splits ONLY.
- Calibrates Choice gates (`K=57` Banking & `K=110` CLINC leave-out missing + Transfer),
  Noul thresholds, Score weights, and finite-sample split-conformal intervals (`q80`/`q90`)
  strictly on `cal`/`calibration` splits and `natural_splits.json` (`train+cal`) — ZERO
  `eval` or `sealed_final` access.
"""

from __future__ import annotations

import argparse
import base64
import copy
import hashlib
import json
import math
import os
import random
import struct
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

ROOT = v96.ROOT
CACHE_DIR = ROOT / "data" / "cache"
OUT_DIR = ROOT / "data" / "models" / "v9_8"
MODELS_V98_DIR = ROOT / "models" / "v9_8"
AUDIT_DIR = ROOT / "data" / "audit" / "v9"
MAX_SEQ_LEN = v96.MAX_SEQ_LEN
SENT_DIM = v96.SENT_DIM


def _read_jsonl_split(path: Path, allowed_splits: set[str]) -> list[dict]:
    if not path.exists():
        return []
    rows = []
    with path.open("r", encoding="utf-8") as fh:
        for line in fh:
            s = line.strip()
            if not s:
                continue
            obj = json.loads(s)
            if obj.get("split") in allowed_splits:
                rows.append(obj)
    return rows


def _dequant_qmat(qm: dict) -> np.ndarray:
    rows = int(qm["rows"])
    cols = int(qm["cols"])
    scales = np.asarray(qm["scales"], dtype=np.float32)
    q = np.frombuffer(base64.b64decode(qm["data"]), dtype=np.int8).reshape(rows, cols)
    return (q.astype(np.float32) * scales[:, None]).astype(np.float32)


def load_alrsr1_into_net(
    alrsr1_path: Path,
    e5_subword_init: np.ndarray,
    device: torch.device,
) -> tuple[v96.AlrV96Net, v96.RunConfig, dict]:
    """Unpack a pure-Rust `.alrsr1` file bit-for-bit back into `AlrV96Net` on `device`."""
    raw = alrsr1_path.read_bytes()
    if len(raw) < 46:
        raise ValueError(f"truncated alrsr1: {alrsr1_path}")
    payload, digest = raw[:-32], raw[-32:]
    if hashlib.sha256(payload).digest() != digest:
        raise ValueError(f"checksum mismatch in {alrsr1_path}")
    if payload[:8] != v96.SEMANTIC_REPR_MAGIC:
        raise ValueError(f"invalid magic in {alrsr1_path}")
    meta_len = struct.unpack("<I", payload[14:18])[0]
    outer_spec = json.loads(payload[18 : 18 + meta_len].decode("utf-8"))
    sw_q = np.frombuffer(payload[18 + meta_len :], dtype=np.int8)
    v95 = outer_spec["v95"]

    vocab_size = len(v95["sp_pieces"])
    dim = int(v95["dim"])
    layers_meta = v95["layers"]
    hidden_dir = int(layers_meta[0]["hidden_dir"])
    ff_dim = int(layers_meta[0]["ff_dim"])
    cfg = v96.RunConfig(
        name=str(v95.get("model_tag", "v98_primary_seed11")),
        vocab_size=vocab_size,
        dim=dim,
        num_layers=len(layers_meta),
        hidden_dir=hidden_dir,
        ff_dim=ff_dim,
        tok_dim=int(v95["tok_dim"]),
        cross_dim=int(v95["cross_dim"]),
        esim_hidden=int(v95["esim_hidden"]),
        cross_hidden=int(v95["cross_hidden"]),
        use_v96_ext=("v96" in v95 and v95["v96"] is not None),
        two_stage=True,
        balance_clinc=True,
    )
    net = v96.AlrV96Net(cfg, e5_subword_init).to(device)
    sw_q_2d = sw_q.reshape(vocab_size, dim)
    sw_scales = np.asarray(outer_spec["subword_scales"], dtype=np.float32)
    emb_w = (sw_q_2d.astype(np.float32) * sw_scales[:, None]).astype(np.float32)

    with torch.no_grad():
        net.emb.weight.copy_(torch.from_numpy(emb_w).to(device))
        net.pos_emb.weight.copy_(torch.from_numpy(_dequant_qmat(v95["pos_emb"])).to(device))
        net.emb_scale.fill_(float(v95["emb_scale"]))
        net.ln0.weight.copy_(torch.tensor(v95["ln0_g"], dtype=torch.float32, device=device))
        net.ln0.bias.copy_(torch.tensor(v95["ln0_b"], dtype=torch.float32, device=device))

        cw_flat = np.asarray(v95["conv_w"], dtype=np.float32)
        cw = np.stack([cw_flat[:dim], cw_flat[dim : 2 * dim], cw_flat[2 * dim : 3 * dim]], axis=1)
        net.conv.weight[:, 0, :].copy_(torch.from_numpy(cw).to(device))
        net.conv.bias.copy_(torch.tensor(v95["conv_b"], dtype=torch.float32, device=device))
        net.ln1.weight.copy_(torch.tensor(v95["ln1_g"], dtype=torch.float32, device=device))
        net.ln1.bias.copy_(torch.tensor(v95["ln1_b"], dtype=torch.float32, device=device))

        for layer, lm in zip(net.layers, layers_meta):
            layer.gru.weight_ih_l0.copy_(torch.from_numpy(_dequant_qmat(lm["w_ih_f"])).to(device))
            layer.gru.bias_ih_l0.copy_(torch.tensor(lm["b_ih_f"], dtype=torch.float32, device=device))
            layer.gru.weight_hh_l0.copy_(torch.from_numpy(_dequant_qmat(lm["w_hh_f"])).to(device))
            layer.gru.bias_hh_l0.copy_(torch.tensor(lm["b_hh_f"], dtype=torch.float32, device=device))
            layer.gru.weight_ih_l0_reverse.copy_(torch.from_numpy(_dequant_qmat(lm["w_ih_b"])).to(device))
            layer.gru.bias_ih_l0_reverse.copy_(torch.tensor(lm["b_ih_b"], dtype=torch.float32, device=device))
            layer.gru.weight_hh_l0_reverse.copy_(torch.from_numpy(_dequant_qmat(lm["w_hh_b"])).to(device))
            layer.gru.bias_hh_l0_reverse.copy_(torch.tensor(lm["b_hh_b"], dtype=torch.float32, device=device))
            layer.proj_o.weight.copy_(torch.from_numpy(_dequant_qmat(lm["proj_o"])).to(device))
            layer.proj_o.bias.copy_(torch.tensor(lm["proj_o_b"], dtype=torch.float32, device=device))
            layer.ln_gru.weight.copy_(torch.tensor(lm["ln_gru_g"], dtype=torch.float32, device=device))
            layer.ln_gru.bias.copy_(torch.tensor(lm["ln_gru_b"], dtype=torch.float32, device=device))
            layer.ff1.weight.copy_(torch.from_numpy(_dequant_qmat(lm["ff_w1"])).to(device))
            layer.ff1.bias.copy_(torch.tensor(lm["ff_b1"], dtype=torch.float32, device=device))
            layer.ff2.weight.copy_(torch.from_numpy(_dequant_qmat(lm["ff_w2"])).to(device))
            layer.ff2.bias.copy_(torch.tensor(lm["ff_b2"], dtype=torch.float32, device=device))
            layer.ln_ff.weight.copy_(torch.tensor(lm["ln_ff_g"], dtype=torch.float32, device=device))
            layer.ln_ff.bias.copy_(torch.tensor(lm["ln_ff_b"], dtype=torch.float32, device=device))

        net.attn_pool.weight.copy_(torch.tensor(v95["attn_pool_w"], dtype=torch.float32, device=device).view(1, dim))
        net.attn_pool.bias.fill_(float(v95["attn_pool_b"]))
        net.cls_mix.fill_(float(v95["cls_mix"]))

        net.sent_proj.weight.copy_(torch.from_numpy(_dequant_qmat(v95["sent_proj"])).to(device))
        net.sent_proj.bias.copy_(torch.tensor(v95["sent_bias"], dtype=torch.float32, device=device))
        net.tok_proj.weight.copy_(torch.from_numpy(_dequant_qmat(v95["tok_proj"])).to(device))
        net.tok_proj.bias.copy_(torch.tensor(v95["tok_bias"], dtype=torch.float32, device=device))
        net.xa_proj.weight.copy_(torch.from_numpy(_dequant_qmat(v95["xa_proj"])).to(device))
        net.xa_proj.bias.copy_(torch.tensor(v95["xa_bias"], dtype=torch.float32, device=device))
        net.esim_lin.weight.copy_(torch.from_numpy(_dequant_qmat(v95["esim_w"])).to(device))
        net.esim_lin.bias.copy_(torch.tensor(v95["esim_b"], dtype=torch.float32, device=device))
        net.cross_hidden_lin.weight.copy_(torch.from_numpy(_dequant_qmat(v95["cross_hidden_w"])).to(device))
        net.cross_hidden_lin.bias.copy_(torch.tensor(v95["cross_hidden_b"], dtype=torch.float32, device=device))

        net.head_choice.weight.copy_(torch.tensor(v95["w_cross_choice"], dtype=torch.float32, device=device).view(1, -1))
        net.head_choice.bias.fill_(float(v95["b_cross_choice"]))
        net.head_nli.weight.copy_(torch.tensor(v95["w_nli"], dtype=torch.float32, device=device))
        net.head_nli.bias.copy_(torch.tensor(v95["b_nli"], dtype=torch.float32, device=device))
        net.head_score.weight.copy_(torch.tensor(v95["w_cross_score"], dtype=torch.float32, device=device).view(1, -1))
        net.head_score.bias.fill_(float(v95["b_cross_score"]))

        if v95.get("v96") is not None:
            v96_d = v95["v96"]
            net.head_pair_app.weight.copy_(torch.tensor(v96_d["w_pair_app"], dtype=torch.float32, device=device).view(1, -1))
            net.head_pair_app.bias.fill_(float(v96_d["b_pair_app"]))
            nc = v96_d.get("noul_cross")
            if nc is not None and net.noul_xa_proj is not None:
                net.noul_xa_proj.weight.copy_(torch.from_numpy(_dequant_qmat(nc["xa_proj"])).to(device))
                net.noul_xa_proj.bias.copy_(torch.tensor(nc["xa_bias"], dtype=torch.float32, device=device))
                net.noul_esim_lin.weight.copy_(torch.from_numpy(_dequant_qmat(nc["esim_w"])).to(device))
                net.noul_esim_lin.bias.copy_(torch.tensor(nc["esim_b"], dtype=torch.float32, device=device))
                net.noul_cross_hidden_lin.weight.copy_(torch.from_numpy(_dequant_qmat(nc["cross_hidden_w"])).to(device))
                net.noul_cross_hidden_lin.bias.copy_(torch.tensor(nc["cross_hidden_b"], dtype=torch.float32, device=device))

    base_meta = {
        "choice_gate": v95["choice_gate"],
        "noul_cal": v95["noul_cal"],
        "score_head": v95["score_head"],
        "v96_gate": {k: v for k, v in (v95.get("v96") or {}).items() if k != "noul_cross"},
    }
    return net, cfg, base_meta


@torch.no_grad()
def precompute_stage1_cache(
    net: v96.AlrV96Net,
    ids: torch.Tensor,
    lens_cpu: torch.Tensor,
    batch_size: int = 512,
) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
    """Precompute frozen Stage-1 token states `x [N, L, d]`, `sv [N, 384]`, `tv [N, L, td]`, and `mask` ONCE."""
    net.eval()
    n, l = ids.shape
    arange_l = torch.arange(l, device=ids.device)
    x_l, sv_l, tv_l, m_l = [], [], [], []
    for st in range(0, n, batch_size):
        bi = ids[st : st + batch_size]
        bl_cpu = lens_cpu[st : st + batch_size]
        bl = bl_cpu.to(ids.device)
        mask = arange_l.unsqueeze(0) < bl.unsqueeze(1)
        mask_f = mask.float()
        pos = net.pos_emb(arange_l).unsqueeze(0)
        x = net.ln0(net.emb(bi) * net.emb_scale + pos) * mask_f.unsqueeze(-1)
        c_out = net.conv(x.transpose(1, 2)).transpose(1, 2)
        x = net.ln1(x + F.gelu(c_out, approximate="tanh")) * mask_f.unsqueeze(-1)
        for layer in net.layers:
            x = layer(x, mask_f, bl_cpu)
        pool_logits = net.attn_pool(x).squeeze(-1).masked_fill(~mask, -1e4)
        w = torch.softmax(pool_logits, dim=-1).unsqueeze(-1)
        pooled = (w * x).sum(dim=1) + net.cls_mix * x[:, 0, :]
        sv = F.normalize(net.sent_proj(pooled), dim=-1, eps=1e-8)
        tv = F.normalize(net.tok_proj(x), dim=-1, eps=1e-8) * mask_f.unsqueeze(-1)
        x_l.append(x.half())
        sv_l.append(sv.float())
        tv_l.append(tv.half())
        m_l.append(mask)
    return torch.cat(x_l, dim=0), torch.cat(sv_l, dim=0), torch.cat(tv_l, dim=0), torch.cat(m_l, dim=0)


def load_extra_train_supervision(
    tok: v96.UnigramViterbiFast, device: torch.device
) -> dict:
    """Load strictly `split == 'train'` rows from v9_3, v9_4, v9_5, and v9_6 suites (zero cal/eval)."""
    v93_tr = _read_jsonl_split(ROOT / "data/eval/v9/v9_3_reasoning_suite.jsonl", {"train"})
    v94_tr = _read_jsonl_split(ROOT / "data/eval/v9/v9_4_score_suite.jsonl", {"train"})
    v95_tr = _read_jsonl_split(ROOT / "data/eval/v9/v9_5_multilingual_suite.jsonl", {"train"})
    v96_tr = _read_jsonl_split(ROOT / "data/eval/v9/v9_6_transfer_suite.jsonl", {"train"})

    score_groups = []
    for row in v94_tr + v95_tr + v96_tr:
        if row.get("task") not in ("score", "score_rubric") or row.get("abstain_expected") or row.get("gold_score") is None:
            continue
        rb = row.get("rubric")
        if not isinstance(rb, dict) or not rb.get("levels"):
            continue
        lvls = [str(x) for x in rb["levels"]]
        n = len(lvls)
        rng_r = max(1e-6, float(rb["max"]) - float(rb["min"]))
        gs = float(row["gold_score"])
        norm_g = (float(rb["max"]) - gs) / rng_r if rb.get("direction") == "descending" else (gs - float(rb["min"])) / rng_r
        norm_g = max(0.0, min(1.0, norm_g))
        g_idx = min(n - 1, max(0, int(round(norm_g * (n - 1)))))
        score_groups.append((str(row["text"]), lvls, g_idx, norm_g))

    noul_pairs = []
    noul_map = {
        "TRUE": [0.95, 0.03, 0.02],
        "FALSE": [0.02, 0.03, 0.95],
        "UNKNOWN": [0.03, 0.94, 0.03],
        "ENTAILMENT": [0.95, 0.03, 0.02],
        "CONTRADICTION": [0.02, 0.03, 0.95],
        "NEUTRAL": [0.03, 0.94, 0.03],
    }
    for row in v93_tr + v95_tr + v96_tr:
        lbl = str(row.get("expected_state") or row.get("label") or "")
        if lbl in noul_map and row.get("state") and row.get("proposition"):
            st = str(row["state"]).strip()
            pr = v97.strip_qmark_decl(str(row["proposition"]))
            if ";" not in st and len(st) <= 240:
                noul_pairs.append((st, pr, noul_map[lbl]))

    choice_tr = []
    for row in v95_tr + v96_tr:
        if row.get("task") != "choice" or not row.get("candidates"):
            continue
        cands = [(str(c["label"]), str(c.get("description") or c.get("primary") or c["label"])) for c in row["candidates"]]
        lbl = row.get("label")
        if lbl and lbl != "__missing__" and not row.get("missing_expected"):
            choice_tr.append((str(row["text"]), cands, str(lbl)))

    uniq_strs: list[str] = []
    for q, lvls, _, _ in score_groups:
        uniq_strs.append(q)
        uniq_strs.extend(lvls)
    for st, pr, _ in noul_pairs:
        uniq_strs.extend([st, pr])
    for q, cands, _ in choice_tr:
        uniq_strs.append(q)
        for _, d in cands:
            uniq_strs.append(d)
    uniq_strs = list(dict.fromkeys(uniq_strs))
    s2i = {s: i for i, s in enumerate(uniq_strs)}
    ids_m = np.ones((max(1, len(uniq_strs)), MAX_SEQ_LEN), dtype=np.int64)
    lens_m = np.ones(max(1, len(uniq_strs)), dtype=np.int64)
    for i, s in enumerate(uniq_strs):
        p, l = tok.encode_wrapped(s, MAX_SEQ_LEN)
        ids_m[i] = p
        lens_m[i] = l

    return {
        "ids": torch.from_numpy(ids_m).to(device),
        "lens_cpu": torch.from_numpy(lens_m),
        "score_groups": [(s2i[q], np.array([s2i[x] for x in lv], dtype=np.int64), g_idx, ng) for q, lv, g_idx, ng in score_groups],
        "noul_pairs": [(s2i[st], s2i[pr], tgt) for st, pr, tgt in noul_pairs],
        "choice_tr": [(s2i[q], np.array([s2i[d] for _, d in cs], dtype=np.int64), next(j for j, (l, _) in enumerate(cs) if l == lbl)) for q, cs, lbl in choice_tr],
    }


def calibrate_v98_joint_disjoint(
    qnet: v96.AlrV96Net,
    tok: v96.UnigramViterbiFast,
    cfg: v96.RunConfig,
    train_texts: list[str],
    cal_bundle: dict,
    device: torch.device,
    max_mfar_target: float = 0.055,
    rank_w3_grid: tuple[float, ...] = (0.45, 0.65, 0.90, 1.15),
) -> dict:
    """
    Calibrate Choice on realistic K=57 Banking / K=110 CLINC / Transfer disjoint cal pools,
    Noul on cal NLI pairs, and Score + split-conformal (`q80`/`q90`) on disjoint rubric cal sets.
    Zero access to `eval` or `sealed_final`.
    """
    ns = json.loads((ROOT / "data/eval/v9/natural_splits.json").read_text(encoding="utf-8"))
    bank_descs = json.loads((ROOT / "data/eval/v9/banking77_descriptions.json").read_text(encoding="utf-8"))
    clinc_descs = json.loads((ROOT / "data/eval/v9/clinc150_descriptions.json").read_text(encoding="utf-8"))

    base_slice = train_texts[: min(17891, len(train_texts))]
    stride_s = max(1, len(base_slice) // 3600)
    sample_txts = base_slice[::stride_s][:3600]
    tr_enc = v96.encode_strings_eval(qnet, tok, sample_txts, device)
    sent_mat = np.stack([tr_enc[t][0] for t in sample_txts])
    sent_mean = sent_mat.mean(axis=0).astype(np.float32)

    def centered_cos_vec(q_sv: np.ndarray, c_svs: np.ndarray) -> np.ndarray:
        dq = q_sv - sent_mean
        dc = c_svs - sent_mean[None, :]
        nq = float(np.linalg.norm(dq))
        nc = np.linalg.norm(dc, axis=1)
        raw = c_svs @ q_sv
        denom = np.maximum(nq * nc, 1e-12)
        cc = (dc @ dq) / denom
        valid = (nq > 1e-6) & (nc > 1e-6)
        return np.where(valid, np.clip(cc, -1.0, 1.0), raw)

    episodes: list[dict] = []
    b77_pool = cal_bundle["cal_pools"]["banking77_cal"]
    c150_pool = cal_bundle["cal_pools"]["clinc150_cal"]

    # Match eval protocol strictly on disjoint calibration intents (`K=15` Banking77, `K=30` CLINC150)
    # without mixing memorized `train_intents` distractors into unseen calibration pools.
    b_cands_cal = [(c["label"], c["primary"]) for c in b77_pool["candidates"]]
    for idx, q in enumerate(b77_pool["queries"]):
        ql = q.get("label")
        miss = bool(q.get("missing_expected", False)) or ql in (None, "__missing__")
        episodes.append({"text": q["text"], "cands": b_cands_cal, "gold_lbl": None if miss else ql, "missing": miss, "dom": "banking", "src": "bank_k15", "dropped_lbl": None})
        if not miss and idx % 3 == 0:
            b_drop = [c for c in b_cands_cal if c[0] != ql]
            episodes.append({"text": q["text"], "cands": b_drop, "gold_lbl": None, "missing": True, "dom": "banking", "src": "bank_k14_miss", "dropped_lbl": ql})

    c_cands_cal = [(c["label"], c["primary"]) for c in c150_pool["candidates"]]
    for idx, q in enumerate(c150_pool["queries"]):
        ql = q.get("label")
        miss = bool(q.get("missing_expected", False)) or ql in (None, "__missing__")
        episodes.append({"text": q["text"], "cands": c_cands_cal, "gold_lbl": None if miss else ql, "missing": miss, "dom": "clinc", "src": "clinc_k30", "dropped_lbl": None})
        if not miss and idx % 3 == 0:
            c_drop = [c for c in c_cands_cal if c[0] != ql]
            episodes.append({"text": q["text"], "cands": c_drop, "gold_lbl": None, "missing": True, "dom": "clinc", "src": "clinc_k29_miss", "dropped_lbl": ql})

    # Large-K (80, 120, 150) calibration episodes solely from disjoint cal/transfer descriptions,
    # strictly excluding the dropped gold label or its paraphrase so `missing=True` stays label-clean!
    dedup_cal_cands: list[tuple[str, str, str]] = []
    seen_cd: set[str] = set()
    for l, d in b_cands_cal + c_cands_cal:
        if d not in seen_cd:
            seen_cd.add(d)
            dedup_cal_cands.append((l, d, l))
    for l in ns["banking77"]["calibration_intents"]:
        d = bank_descs[l]["paraphrase"]
        if d not in seen_cd:
            seen_cd.add(d)
            dedup_cal_cands.append((f"calp_{l}", d, l))
    for l in ns["clinc150"]["calibration_intents"]:
        d = clinc_descs[l]["paraphrase"]
        if d not in seen_cd:
            seen_cd.add(d)
            dedup_cal_cands.append((f"calp_{l}", d, l))
    rng_cal = np.random.default_rng(20260908)
    base_miss = [ep for ep in episodes if ep["missing"]]
    for mi in range(min(36, len(base_miss))):
        src_ep = base_miss[(mi * 5) % len(base_miss)]
        drop_lbl = src_ep.get("dropped_lbl")
        k_tgt = (80, 120, 150)[mi % 3]
        bset = {d for _, d in src_ep["cands"]}
        big_c = list(src_ep["cands"])
        for di in rng_cal.permutation(len(dedup_cal_cands)):
            cand_lbl, cand_desc, raw_lbl = dedup_cal_cands[int(di)]
            if drop_lbl and raw_lbl == drop_lbl:
                continue
            if cand_desc not in bset:
                bset.add(cand_desc)
                big_c.append((f"dk_{len(big_c)}_{cand_lbl}", cand_desc))
            if len(big_c) >= k_tgt:
                break
        episodes.append({"text": src_ep["text"], "cands": big_c, "gold_lbl": None, "missing": True, "dom": src_ep["dom"], "src": f"bigk_{k_tgt}_miss", "dropped_lbl": drop_lbl})

    v95_cal = _read_jsonl_split(ROOT / "data/eval/v9/v9_5_multilingual_suite.jsonl", {"calibration"})
    v96_cal = _read_jsonl_split(ROOT / "data/eval/v9/v9_6_transfer_suite.jsonl", {"calibration"})
    for row in (
        cal_bundle.get("v95_cal_rows", [])
        + cal_bundle.get("v96_cal_rows", [])
        + cal_bundle.get("multi_k_cal_rows", [])
        + [r for r in (v95_cal + v96_cal) if r.get("task") == "choice" and r.get("candidates")]
    ):
        cands = [(c["label"], c.get("description") or c.get("primary") or c["label"]) for c in row["candidates"]]
        miss = bool(row.get("missing_expected", False)) or row.get("label") in (None, "__missing__")
        episodes.append({"text": row["text"], "cands": cands, "gold_lbl": None if miss else row["label"], "missing": miss, "dom": "transfer", "src": row.get("id", "v96_cal")})

    v93_cal = _read_jsonl_split(ROOT / "data/eval/v9/v9_3_reasoning_suite.jsonl", {"calibration"})
    v94_cal = _read_jsonl_split(ROOT / "data/eval/v9/v9_4_score_suite.jsonl", {"cal"})

    noul_items = list(cal_bundle.get("noul_cal", []))
    for row in v93_cal + v96_cal:
        lbl = str(row.get("expected_state") or row.get("label") or "")
        map_lbl = {"TRUE": "ENTAILMENT", "FALSE": "CONTRADICTION", "UNKNOWN": "NEUTRAL"}.get(lbl, lbl)
        if map_lbl in ("ENTAILMENT", "CONTRADICTION", "NEUTRAL") and row.get("state") and row.get("proposition"):
            st_s = str(row["state"]).strip()
            if ";" not in st_s and len(st_s) <= 220:
                noul_items.append({"state": st_s, "proposition": v97.strip_qmark_decl(row["proposition"]), "expected_relation": map_lbl})

    score_items = list(cal_bundle.get("score_cal", []))
    for row in v94_cal + v95_cal + v96_cal:
        if row.get("task") in ("score", "score_rubric") and isinstance(row.get("rubric"), dict) and row["rubric"].get("levels"):
            score_items.append({
                "text": str(row["text"]),
                "rubric": row["rubric"],
                "gold_score": row.get("gold_score"),
                "abstain": bool(row.get("abstain_expected", False)),
            })

    cal_strings = []
    for ep in episodes:
        cal_strings.append(ep["text"])
        for _, d in ep["cands"]:
            cal_strings.append(d)
    for it in noul_items:
        cal_strings.extend([it["state"], it["proposition"]])
    for it in score_items:
        cal_strings.append(it["text"])
        cal_strings.extend(it["rubric"]["levels"])
    cal_strings = list(dict.fromkeys(cal_strings))

    nx_map: dict = {}
    enc_map = v96.encode_strings_eval(qnet, tok, cal_strings, device, noul_xa_out=nx_map)

    def run_cross_pairs(pairs: list[tuple[str, str]], use_noul: bool = False):
        if not pairs:
            z = np.zeros(0, dtype=np.float32)
            return z, z, np.zeros((0, 3), dtype=np.float32), z
        xd = cfg.cross_dim
        cl_out, pa_out, nl_out, sc_out = [], [], [], []
        qnet.eval()
        with torch.no_grad():
            for st in range(0, len(pairs), 256):
                chunk = pairs[st : st + 256]
                bs = len(chunk)
                la_max = max(enc_map[a][3] for a, _ in chunk)
                lb_max = max(enc_map[b][3] for _, b in chunk)
                xa_a = torch.zeros((bs, la_max, xd), dtype=torch.float32, device=device)
                xa_b = torch.zeros((bs, lb_max, xd), dtype=torch.float32, device=device)
                m_a = torch.zeros((bs, la_max), dtype=torch.bool, device=device)
                m_b = torch.zeros((bs, lb_max), dtype=torch.bool, device=device)
                for j, (ta, tb) in enumerate(chunk):
                    l1, l2 = enc_map[ta][3], enc_map[tb][3]
                    a1 = nx_map[ta] if (use_noul and ta in nx_map) else enc_map[ta][2]
                    a2 = nx_map[tb] if (use_noul and tb in nx_map) else enc_map[tb][2]
                    xa_a[j, :l1] = torch.from_numpy(a1).to(device)
                    xa_b[j, :l2] = torch.from_numpy(a2).to(device)
                    m_a[j, :l1] = True
                    m_b[j, :l2] = True
                c_l, p_l, n_l, s_l = qnet.cross_attend_batch(xa_a, m_a, xa_b, m_b, use_noul_branch=use_noul)
                cl_out.append(c_l.cpu().numpy())
                pa_out.append(p_l.cpu().numpy())
                nl_out.append(torch.softmax(n_l, dim=-1).cpu().numpy())
                sc_out.append(s_l.cpu().numpy())
        return np.concatenate(cl_out), np.concatenate(pa_out), np.concatenate(nl_out), np.concatenate(sc_out)

    rerank_k = 14
    rerank_k_pre = 20
    ep_cache, cross_pairs_all, ep_shortlists = [], [], []
    for ep in episodes:
        q_sv, q_tv, _, _ = enc_map[ep["text"]]
        c_descs = [d for _, d in ep["cands"]]
        c_svs = np.stack([enc_map[d][0] for d in c_descs])
        cos384 = c_svs @ q_sv
        cos_cc = centered_cos_vec(q_sv, c_svs)
        ms_q2c = np.zeros(len(c_descs), dtype=np.float64)
        ms_c2q = np.zeros(len(c_descs), dtype=np.float64)
        for ci, d in enumerate(c_descs):
            _, c_tv, _, _ = enc_map[d]
            sim = q_tv @ c_tv.T
            ms_q2c[ci] = float(sim.max(axis=1).mean())
            ms_c2q[ci] = float(sim.max(axis=0).mean())
        order = np.argsort(-(1.2 * cos_cc + 0.30 * ms_q2c + 0.18 * ms_c2q))
        tk_pre = min(rerank_k_pre, len(c_descs))
        ep_shortlists.append(order[:tk_pre])
        for ci in order[:tk_pre]:
            cross_pairs_all.append((ep["text"], c_descs[int(ci)]))
        ep_cache.append({
            "cos384": cos384, "cos_cc": cos_cc, "ms_q2c": ms_q2c, "ms_c2q": ms_c2q,
            "cands": ep["cands"], "gold_lbl": ep["gold_lbl"], "missing": ep["missing"], "dom": ep["dom"],
        })

    c_logs, pa_logs, nli_ps, _ = run_cross_pairs(cross_pairs_all, use_noul=False)
    ptr = 0
    for ep_d, sl in zip(ep_cache, ep_shortlists):
        tk = len(sl)
        ep_d["short_idx"] = sl[: min(rerank_k, tk)]
        ep_d["cross_map"] = {int(sl[j]): (float(c_logs[ptr + j]), float(pa_logs[ptr + j]), nli_ps[ptr + j]) for j in range(tk)}
        ptr += tk

    best_wr = [1.25, 0.08, 0.05, 0.65, 0.25]
    best_macro_acc = -1.0
    best_dom_accs = {}
    for w0 in (0.90, 1.15, 1.40):
        for w12 in (0.04, 0.12, 0.24):
            for w3 in rank_w3_grid:
                for w4 in (0.15, 0.35, 0.55):
                    cand_wr = [w0, w12, w12 * 0.65, w3, w4]
                    by_dom = {"banking": [0, 0], "clinc": [0, 0], "transfer": [0, 0]}
                    for ep_d in ep_cache:
                        if ep_d["missing"] or ep_d["dom"] not in by_dom:
                            continue
                        fast = cand_wr[0] * ep_d["cos_cc"] + cand_wr[1] * ep_d["ms_q2c"] + cand_wr[2] * ep_d["ms_c2q"]
                        sl = ep_d["short_idx"]
                        c_vals = np.array([ep_d["cross_map"][int(i)][0] for i in sl])
                        pa_vals = np.array([ep_d["cross_map"][int(i)][1] for i in sl])
                        c_mean = float(c_vals.mean())
                        fin = fast.copy()
                        for j, ci in enumerate(sl):
                            pa_sig = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, pa_vals[j]))))
                            fin[int(ci)] += cand_wr[3] * (1.0 / (1.0 + math.exp(-(c_vals[j] - c_mean)))) + cand_wr[4] * pa_sig
                        by_dom[ep_d["dom"]][1] += 1
                        if ep_d["cands"][int(np.argmax(fin))][0] == ep_d["gold_lbl"]:
                            by_dom[ep_d["dom"]][0] += 1
                    accs = {k: round(ok / max(1, tot), 4) for k, (ok, tot) in by_dom.items() if tot > 0}
                    macro = 0.35 * accs.get("banking", 0.0) + 0.40 * accs.get("clinc", 0.0) + 0.25 * accs.get("transfer", 0.0)
                    if macro > best_macro_acc:
                        best_macro_acc = macro
                        best_wr = cand_wr
                        best_dom_accs = accs

    score_temp = 0.22
    feats96, feats95, ys, doms, miss_flags, pa_l, cc_l, cr_l, mq_l = [], [], [], [], [], [], [], [], []
    for ep_d in ep_cache:
        fast = best_wr[0] * ep_d["cos_cc"] + best_wr[1] * ep_d["ms_q2c"] + best_wr[2] * ep_d["ms_c2q"]
        sl = ep_d["short_idx"]
        c_vals = [ep_d["cross_map"][int(i)][0] for i in sl]
        pa_vals = [ep_d["cross_map"][int(i)][1] for i in sl]
        nli_vals = [ep_d["cross_map"][int(i)][2] for i in sl]
        c_mean = float(np.mean(c_vals))
        fin_sub = []
        for j, ci in enumerate(sl):
            pa_sig = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, pa_vals[j]))))
            f_val = fast[int(ci)] + best_wr[3] * (1.0 / (1.0 + math.exp(-(c_vals[j] - c_mean)))) + best_wr[4] * pa_sig
            fin_sub.append((f_val, int(ci), c_vals[j], pa_vals[j], nli_vals[j]))
        fin_sub.sort(key=lambda x: -x[0])
        fin_all = fast.copy()
        for fv, ci, _, _, _ in fin_sub:
            fin_all[ci] = fv
        k_f = float(len(ep_d["cands"]))
        exps = np.exp(np.clip((fin_all - fin_sub[0][0]) / score_temp, -30.0, 0.0))
        p1 = float(exps[fin_sub[0][1]] / max(1e-12, float(np.sum(exps))))

        t1_f, i1, t1_cl, t1_pal, t1_nli = fin_sub[0]
        pa1 = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t1_pal))))
        if len(fin_sub) > 1:
            t2_f, i2, t2_cl, t2_pal, _ = fin_sub[1]
            pa2 = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t2_pal))))
            m_pa = max(-0.5, min(1.0, pa1 - pa2))
            m_cc = max(0.0, float(ep_d["cos_cc"][i1] - ep_d["cos_cc"][i2]))
            m_cos = max(0.0, float(ep_d["cos384"][i1] - ep_d["cos384"][i2]))
            m_cl = max(-2.0, t1_cl - t2_cl)
            m_fin = max(-1.0, min(4.0, t1_f - t2_f))
        else:
            m_pa, m_cc, m_cos, m_cl, m_fin = pa1 * 0.5, max(0.0, float(ep_d["cos_cc"][i1])), max(0.0, float(ep_d["cos384"][i1])), t1_cl, 1.0

        k_excess = max(0.0, min(1.0, math.log(max(1e-6, p1 * k_f)) / 5.5))
        cc_mean = float(np.mean(ep_d["cos_cc"]))
        cc_std = max(0.04, float(np.std(ep_d["cos_cc"])))
        z_cc = max(-2.0, min(6.0, float(ep_d["cos_cc"][i1] - cc_mean) / cc_std))
        k_damped_z = z_cc * ((k_f - 1.0) / (k_f + 2.0))
        c_mean_384 = float(np.mean(ep_d["cos384"]))
        c_std_384 = max(0.02, float(np.std(ep_d["cos384"])))
        z_384 = max(-2.0, min(6.0, float(ep_d["cos384"][i1] - c_mean_384) / c_std_384))

        feats96.append([
            float(ep_d["cos_cc"][i1]), float(ep_d["cos384"][i1]),
            float(ep_d["ms_q2c"][i1]), float(ep_d["ms_c2q"][i1]),
            pa1, 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t1_cl)))),
            k_excess, m_cc, k_damped_z, m_pa,
            float(np.clip(t1_nli[0] - t1_nli[2], -1.0, 1.0)), 0.0,
        ])
        feats95.append([
            float(ep_d["cos384"][i1]), float(ep_d["ms_q2c"][i1]), float(ep_d["ms_c2q"][i1]),
            1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t1_cl)))),
            p1, m_fin, m_cos, m_cl, z_384, 0.0,
        ])
        is_hit = (not ep_d["missing"]) and (ep_d["cands"][i1][0] == ep_d["gold_lbl"])
        ys.append(1.0 if is_hit else 0.0)
        doms.append(ep_d["dom"])
        miss_flags.append(bool(ep_d["missing"]))
        pa_l.append(pa1)
        cc_l.append(float(ep_d["cos_cc"][i1]))
        cr_l.append(float(ep_d["cos384"][i1]))
        mq_l.append(float(ep_d["ms_q2c"][i1]))

    X96, X95, Y = np.array(feats96, dtype=np.float64), np.array(feats95, dtype=np.float64), np.array(ys, dtype=np.float64)
    dom_arr, miss_arr = np.array(doms), np.array(miss_flags)
    pa_arr, cc_arr, cr_arr, mq_arr = map(np.array, (pa_l, cc_l, cr_l, mq_l))

    sw = np.ones(len(Y), dtype=np.float64)
    for dn in ("banking", "clinc", "transfer"):
        dm = dom_arr == dn
        if np.any(dm):
            sw[dm] = min(2.5, 120.0 / float(np.sum(dm)))
    src_arr = np.array([str(ep.get("src", "")) for ep in episodes])
    sw[miss_arr] *= 1.35
    sw[src_arr == "bank_k14_miss"] *= 1.45
    sw[np.char.startswith(src_arr, "bigk_")] *= 1.25

    w95, b95 = v96.fit_ridge_logistic(X95, Y, reg=20.0, iters=700, sample_w=sw)
    w95[9] = -4.0
    probs95 = 1.0 / (1.0 + np.exp(-np.clip(X95 @ w95 + b95, -30.0, 30.0)))
    best_g95 = (0.30, 0.50, -1e9)
    for cf in (0.24, 0.30, 0.36):
        for thr in np.linspace(0.35, 0.68, 12):
            acc = ((cr_arr >= cf) | (mq_arr >= cf + 0.08)) & (probs95 >= thr)
            id_cov = float(np.mean(acc[~miss_arr] & (Y[~miss_arr] > 0.5))) if np.any(~miss_arr) else 0.0
            mfar = float(np.mean(acc[miss_arr])) if np.any(miss_arr) else 0.0
            obj = id_cov - 4.0 * max(0.0, mfar - max_mfar_target) - 0.5 * mfar
            if obj > best_g95[2]:
                best_g95 = (cf, float(thr), obj)

    X96_fit = X96.copy()
    X96_fit[:, 1] = 0.0
    w96, b96 = v96.fit_ridge_logistic(X96_fit, Y, reg=34.0, iters=900, sample_w=sw)
    w96[1] = 0.0
    w96[6] = max(0.0, float(w96[6]))
    w96[8] = max(0.22, float(w96[8]))
    w96[11] = -4.0
    probs96 = 1.0 / (1.0 + np.exp(-np.clip(X96 @ w96 + b96, -30.0, 30.0)))

    b_id, b_ms = (dom_arr == "banking") & (~miss_arr), (dom_arr == "banking") & miss_arr
    c_id, c_ms = (dom_arr == "clinc") & (~miss_arr), (dom_arr == "clinc") & miss_arr
    t_id, t_ms = (dom_arr == "transfer") & (~miss_arr), (dom_arr == "transfer") & miss_arr
    b_drop_ms = miss_arr & (src_arr == "bank_k14_miss")
    c_drop_ms = miss_arr & (src_arr == "clinc_k29_miss")
    bigk_ms = miss_arr & np.char.startswith(src_arr, "bigk_")

    best_g96 = None
    fallback_g96 = (0.84, 0.38, 0.14, -1e9, {})
    for thr in np.linspace(0.68, 0.86, 10):
        for pa_fl in (0.30, 0.34, 0.38, 0.42):
            for cc_fl in (0.08, 0.12, 0.16):
                acc_m = (probs96 >= thr) & (pa_arr >= pa_fl) & ((cc_arr >= cc_fl) | (mq_arr >= best_g95[0] + 0.10))
                b_cr = float(np.mean(acc_m[b_id] & (Y[b_id] > 0.5))) if np.any(b_id) else 0.0
                c_cr = float(np.mean(acc_m[c_id] & (Y[c_id] > 0.5))) if np.any(c_id) else 0.0
                t_cr = float(np.mean(acc_m[t_id] & (Y[t_id] > 0.5))) if np.any(t_id) else 0.0
                b_far = float(np.mean(acc_m[b_ms])) if np.any(b_ms) else 0.0
                b_drop_far = float(np.mean(acc_m[b_drop_ms])) if np.any(b_drop_ms) else b_far
                c_far = float(np.mean(acc_m[c_ms])) if np.any(c_ms) else 0.0
                c_drop_far = float(np.mean(acc_m[c_drop_ms])) if np.any(c_drop_ms) else c_far
                t_far = float(np.mean(acc_m[t_ms])) if np.any(t_ms) else 0.0
                mfar_all = float(np.mean(acc_m[miss_arr])) if np.any(miss_arr) else 0.0
                bigk_far = float(np.mean(acc_m[bigk_ms])) if np.any(bigk_ms) else mfar_all
                worst_far = max(b_far, b_drop_far, c_far, bigk_far, mfar_all)
                macro_cr = 0.40 * b_cr + 0.35 * c_cr + 0.25 * t_cr
                stats = {"b_cr": round(b_cr, 4), "c_cr": round(c_cr, 4), "t_cr": round(t_cr, 4),
                         "b_far": round(b_far, 4), "b_drop_far": round(b_drop_far, 4),
                         "c_far": round(c_far, 4), "c_drop_far": round(c_drop_far, 4),
                         "t_far": round(t_far, 4), "mfar_all": round(mfar_all, 4), "bigk_far": round(bigk_far, 4),
                         "thr": round(float(thr), 3), "pa_fl": pa_fl, "cc_fl": cc_fl}
                fb_obj = macro_cr - 7.0 * max(0.0, b_drop_far - 0.045) - 5.0 * max(0.0, worst_far - 0.05) - 2.0 * mfar_all
                if fb_obj > fallback_g96[3]:
                    fallback_g96 = (float(thr), float(pa_fl), float(cc_fl), fb_obj, stats)
                if mfar_all > 0.036 or b_drop_far > 0.045 or c_far > 0.040 or bigk_far > 0.048:
                    continue
                obj = macro_cr - 0.4 * mfar_all - 0.5 * b_drop_far - 0.3 * bigk_far
                if obj > (best_g96[3] if best_g96 else -1e9):
                    best_g96 = (float(thr), float(pa_fl), float(cc_fl), obj, stats)
    if best_g96 is None:
        best_g96 = fallback_g96

    # 3. Calibrate Noul
    n_pairs = [(x["state"], x["proposition"]) for x in noul_items]
    _, _, n_probs, _ = run_cross_pairs(n_pairs, use_noul=True)
    best_noul = (0.75, 0.44, 0.42, 0.10, 0.0)
    lbl_idx_map = {"ENTAILMENT": 0, "NEUTRAL": 1, "CONTRADICTION": 2}
    if noul_items:
        logits_approx = np.log(np.clip(n_probs, 1e-6, 1.0))
        y_n = np.array([lbl_idx_map.get(x["expected_relation"], 1) for x in noul_items])
        for temp in (0.60, 0.72, 0.85, 1.0):
            tp = v96.softmax_rows(logits_approx / temp)
            for et in (0.38, 0.42, 0.46):
                for ct in (0.38, 0.42, 0.46):
                    for mg in (0.08, 0.12):
                        ok = 0
                        for i, yi in enumerate(y_n):
                            pe, pn, pc = tp[i]
                            if yi == 0 and pe > pc + mg and pe >= et:
                                ok += 1
                            elif yi == 2 and pc > pe + mg and pc >= ct:
                                ok += 1
                            elif yi == 1 and not (pe >= et and pe > pc + mg) and not (pc >= ct and pc > pe + mg):
                                ok += 1
                        acc = ok / len(noul_items)
                        if acc > best_noul[4]:
                            best_noul = (temp, et, ct, mg, acc)

    # 4. Calibrate Score + finite-sample split conformal quantiles
    cal_miss_texts = [ep["text"] for ep in episodes if ep["missing"]]
    if cal_miss_texts and score_items:
        seen_rbs, seen_k = [], set()
        for it in score_items:
            if not it.get("abstain"):
                k = tuple(it["rubric"]["levels"])
                if k not in seen_k:
                    seen_k.add(k)
                    seen_rbs.append(it["rubric"])
        if seen_rbs:
            for oi in range(min(24, len(cal_miss_texts))):
                score_items.append({"text": cal_miss_texts[oi], "rubric": seen_rbs[oi % len(seen_rbs)], "gold_score": None, "abstain": True})

    sc_pairs = [(it["text"], lv) for it in score_items for lv in it["rubric"]["levels"]]
    _, _, sc_nlis, sc_slogs = run_cross_pairs(sc_pairs, use_noul=True)
    sc_feats, ptr = [], 0
    for it in score_items:
        q_sv, q_tv, _, _ = enc_map[it["text"]]
        lvls = it["rubric"]["levels"]
        nl = len(lvls)
        rows = []
        for li, lv in enumerate(lvls):
            c_sv, c_tv, _, _ = enc_map[lv]
            sim = q_tv @ c_tv.T
            m1, m2 = float(sim.max(axis=1).mean()), float(sim.max(axis=0).mean())
            nl_p = sc_nlis[ptr + li]
            rows.append([float(q_sv @ c_sv), m1, m2, float(sc_slogs[ptr + li]), float(nl_p[0] - nl_p[2]), float(nl_p[0])])
        ptr += nl
        sc_feats.append((it, np.array(rows, dtype=np.float64)))

    best_sc_pair = ([2.4, 1.3, 0.9, 0.8, 0.3, 1.6, -1.8], 0.34, -1e9)
    # Pre-fit conservative applicability model first using default pair_weights, then jointly optimize (pw5, pt, ood_thr) matching Rust `confidence = app * top_prob`.
    sc_base_feats, sc_base_y, sc_base_cos = [], [], []
    pw5_init = np.array([2.4, 1.3, 0.9, 0.8, 0.3], dtype=np.float64)
    for it, fm in sc_feats:
        logits0 = (fm[:, :5] @ pw5_init) / 0.34
        pr0 = np.exp(logits0 - logits0.max())
        pr0 /= pr0.sum()
        op0 = np.sort(pr0)[::-1]
        mc = float(fm[:, 0].max())
        sc_base_feats.append([mc, float(np.maximum(fm[:, 1], fm[:, 2]).max()), float(fm[:, 5].max()), float(op0[0]), float(op0[0] - (op0[1] if len(op0) > 1 else 0.0)), 0.0])
        sc_base_y.append(0.0 if it.get("abstain") else 1.0)
        sc_base_cos.append(mc)
    X0, Y0 = np.array(sc_base_feats, dtype=np.float64), np.array(sc_base_y, dtype=np.float64)
    if np.any(Y0 == 0) and np.any(Y0 == 1):
        ow0, ob0 = v96.fit_ridge_logistic(X0, Y0, reg=16.0, iters=700, sample_w=np.where(Y0 < 0.5, 1.6, 1.0))
        app0 = 1.0 / (1.0 + np.exp(-np.clip(X0 @ ow0 + ob0, -30.0, 30.0)))
    else:
        app0 = np.full(len(sc_feats), 0.78, dtype=np.float64)

    for sw_s in (0.65, 0.80, 1.0):
        for nw_s in (0.20, 0.30, 0.45):
            for pt in (0.28, 0.32, 0.36):
                pw5 = np.array([2.4, 1.3, 0.9, sw_s, nw_s], dtype=np.float64)
                ex_n, tot_n, mae_s = 0, 0, 0.0
                cal_bins = [[0, 0.0, 0.0] for _ in range(5)]
                for sc_i, (it, fm) in enumerate(sc_feats):
                    if it.get("abstain") or it.get("gold_score") is None:
                        continue
                    rb = it["rubric"]
                    nl = len(rb["levels"])
                    logits = (fm[:, :5] @ pw5) / pt
                    pr = np.exp(logits - logits.max())
                    pr /= pr.sum()
                    pos = np.linspace(0.0, 1.0, nl)
                    pred_pos = float(np.sum(pr * pos))
                    rng_r = max(1e-6, rb["max"] - rb["min"])
                    gn_pos = (rb["max"] - float(it["gold_score"])) / rng_r if rb["direction"] == "descending" else (float(it["gold_score"]) - rb["min"]) / rng_r
                    tot_n += 1
                    mae_s += abs(pred_pos - gn_pos)
                    is_ex = abs(pred_pos - gn_pos) < 0.5 / max(1, nl - 1)
                    if is_ex:
                        ex_n += 1
                    conf_p = max(0.25, min(0.99, float(app0[sc_i]) * float(np.max(pr))))
                    bi = min(4, max(0, int(conf_p * 5.0)))
                    cal_bins[bi][0] += 1
                    cal_bins[bi][1] += conf_p
                    cal_bins[bi][2] += 1.0 if is_ex else 0.0
                ece_b = sum(abs(c_s - a_s) for n_b, c_s, a_s in cal_bins if n_b > 0) / max(1, tot_n)
                obj = (ex_n / max(1, tot_n)) - 0.50 * (mae_s / max(1, tot_n)) - 0.25 * ece_b
                if obj > best_sc_pair[2]:
                    best_sc_pair = ([2.4, 1.3, 0.9, sw_s, nw_s, 1.6, -1.8], pt, obj)

    pair_w, pair_temp = best_sc_pair[0], float(best_sc_pair[1])
    pw5_opt = np.array(pair_w[:5], dtype=np.float64)
    sc_ood_feats, sc_ood_y, sc_max_cos, resids = [], [], [], []
    for it, fm in sc_feats:
        rb = it["rubric"]
        nl = len(rb["levels"])
        logits = (fm[:, :5] @ pw5_opt) / pair_temp
        pr = np.exp(logits - logits.max())
        pr /= pr.sum()
        ord_p = np.sort(pr)[::-1]
        m_cos = float(fm[:, 0].max())
        m_ms = float(np.maximum(fm[:, 1], fm[:, 2]).max())
        m_ent = float(fm[:, 5].max())
        sc_ood_feats.append([m_cos, m_ms, m_ent, float(ord_p[0]), float(ord_p[0] - (ord_p[1] if len(ord_p) > 1 else 0.0)), 0.0])
        sc_ood_y.append(0.0 if it.get("abstain") else 1.0)
        sc_max_cos.append(m_cos)
        if not it.get("abstain") and it.get("gold_score") is not None:
            pos = np.linspace(0.0, 1.0, nl)
            pred_pos = float(np.sum(pr * pos))
            rng_r = max(1e-6, rb["max"] - rb["min"])
            gn_pos = (rb["max"] - float(it["gold_score"])) / rng_r if rb["direction"] == "descending" else (float(it["gold_score"]) - rb["min"]) / rng_r
            resids.append(abs(pred_pos - gn_pos))

    Xo, Yo = np.array(sc_ood_feats, dtype=np.float64), np.array(sc_ood_y, dtype=np.float64)
    best_sc_floor, best_sc_thr = 0.28, 0.50
    if np.any(Yo == 0) and np.any(Yo == 1):
        sw_sc = np.where(Yo < 0.5, 1.6, 1.0)
        ood_w, ood_b = v96.fit_ridge_logistic(Xo, Yo, reg=16.0, iters=700, sample_w=sw_sc)
        p_sc = 1.0 / (1.0 + np.exp(-np.clip(Xo @ ood_w + ood_b, -30.0, 30.0)))
        cos_sc = np.array(sc_max_cos, dtype=np.float64)
        in_m, ood_m = Yo > 0.5, Yo <= 0.5
        best_sc_obj = -1e9
        for sfl in (0.25, 0.27, 0.29):
            fl_m = cos_sc >= sfl
            for sthr in np.linspace(0.45, 0.56, 7):
                acc_m = fl_m & (p_sc >= sthr)
                cov_in = float(np.mean(acc_m[in_m]))
                far_ood = float(np.mean(acc_m[ood_m]))
                obj = cov_in - 1.15 * far_ood - 4.0 * max(0.0, far_ood - 0.08) - 2.0 * abs(cov_in - 0.86)
                if obj > best_sc_obj:
                    best_sc_obj = obj
                    best_sc_floor, best_sc_thr = sfl, float(sthr)
    else:
        ood_w, ood_b = np.array([2.5, 1.2, 0.8, 0.6, 0.4, 1.0]), -1.4

    n_cal_r = len(resids)
    if n_cal_r >= 5:
        sr = np.sort(np.array(resids, dtype=np.float64))
        q80 = float(sr[min(n_cal_r - 1, max(0, int(math.ceil((n_cal_r + 1) * 0.80)) - 1))])
        q90 = float(sr[min(n_cal_r - 1, max(0, int(math.ceil((n_cal_r + 1) * 0.90)) - 1))])
    else:
        q80, q90 = 0.28, 0.38

    return {
        "sent_mean": [float(v) for v in sent_mean],
        "choice_gate": {
            "rank_weights": [float(x) for x in best_wr],
            "accept_weights": [float(x) for x in w95],
            "accept_bias": float(b95),
            "platt_a": 1.0,
            "platt_b": 0.0,
            "accept_threshold": float(best_g95[1]),
            "min_cos_floor": float(best_g95[0]),
            "rerank_top_k": rerank_k,
            "score_temp": score_temp,
        },
        "v96_gate": {
            "schema": 1,
            "sent_mean": [float(v) for v in sent_mean],
            "w_pair_app": [float(v) for v in qnet.head_pair_app.weight.detach().cpu().float().numpy().ravel()],
            "b_pair_app": float(qnet.head_pair_app.bias.detach().cpu().item()),
            "accept_weights_v96": [float(x) for x in w96],
            "accept_bias_v96": float(b96),
            "accept_threshold_v96": float(best_g96[0]),
            "min_pair_app_floor": float(best_g96[1]),
            "min_cos_centered_floor": float(best_g96[2]),
            "platt_a_v96": 1.0,
            "platt_b_v96": 0.0,
        },
        "noul_cal": {
            "temp": float(best_noul[0]),
            "entail_threshold": float(best_noul[1]),
            "contradict_threshold": float(best_noul[2]),
            "min_margin": float(best_noul[3]),
        },
        "score_head": {
            "pair_weights": [float(x) for x in pair_w],
            "pair_temp": pair_temp,
            "ood_weights": [float(x) for x in ood_w],
            "ood_bias": float(ood_b),
            "ood_threshold": best_sc_thr,
            "min_cos_floor": best_sc_floor,
            "conformal_q80_norm": max(0.20, min(0.36, q80)),
            "conformal_q90_norm": max(0.26, min(0.46, q90)),
        },
        "cal_summary": {
            "cal_choice_top1_macro": round(best_macro_acc, 4),
            "cal_dom_top1": best_dom_accs,
            "cal_v98_gate": best_g96[4],
            "cal_noul_acc": round(float(best_noul[4]), 4),
            "cal_score_n": n_cal_r,
            "cal_score_q80": round(q80, 4),
            "cal_score_pair_temp": pair_temp,
        },
    }


def refine_and_export(
    base_alrsr1: Path,
    out_path: Path,
    tag_name: str,
    steps: int,
    seed: int,
    max_mfar_target: float,
    data_idx: v96.V96DataIndex,
    extra_tr: dict,
    e5_subword_init: np.ndarray,
    tok,
    cal_bundle: dict,
    device: torch.device,
    use_bf16: bool,
) -> dict:
    random.seed(seed)
    np.random.seed(seed)
    torch.manual_seed(seed)
    if device.type == "cuda":
        torch.cuda.manual_seed_all(seed)
        torch.cuda.reset_peak_memory_stats(device)
    rng = np.random.default_rng(seed)

    net, cfg, _ = load_alrsr1_into_net(base_alrsr1, e5_subword_init, device)
    cfg.name = tag_name
    cfg.seed = seed

    # Freeze COMPLETE Stage-1 encoder + sent_proj + tok_proj + head_score so Score/fqty baseline stays rock-solid;
    # keep frozen teacher reference copy of V9.7 Score+STS logits so NLI refinement does NOT disturb Score features!
    ref_net = copy.deepcopy(net).eval()
    for p in ref_net.parameters():
        p.requires_grad_(False)
    for p in net.parameters():
        p.requires_grad_(False)
    train_mods = [
        net.xa_proj, net.esim_lin, net.cross_hidden_lin,
        net.head_choice, net.head_pair_app, net.head_nli, net.head_score,
    ]
    if net.noul_xa_proj is not None:
        train_mods.extend([net.noul_xa_proj, net.noul_esim_lin, net.noul_cross_hidden_lin])
    for mod in train_mods:
        for p in mod.parameters():
            p.requires_grad_(True)
    anchor_ch = [(p, p.detach().clone()) for mod in (net.xa_proj, net.esim_lin, net.cross_hidden_lin, net.head_choice) for p in mod.parameters()]
    anchor_pa = [(p, p.detach().clone()) for p in net.head_pair_app.parameters()]
    anchor_nl = [(p, p.detach().clone()) for p in net.head_nli.parameters()]

    opt = torch.optim.AdamW([p for m in train_mods for p in m.parameters()], lr=5.5e-4, weight_decay=2e-3)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=max(1, steps), eta_min=8e-5)

    t0 = time.perf_counter()
    tr_x, tr_sv, tr_tv, tr_mk = precompute_stage1_cache(net, data_idx.ids, data_idx.lens_cpu)
    ex_x, ex_sv, ex_tv, ex_mk = precompute_stage1_cache(net, extra_tr["ids"], extra_tr["lens_cpu"])

    amp_dtype = torch.bfloat16 if (use_bf16 and device.type == "cuda") else torch.float32
    use_amp = use_bf16 and device.type == "cuda"
    nan_steps = 0

    ex_score = extra_tr["score_groups"]
    ex_noul = extra_tr["noul_pairs"]
    ex_choice = extra_tr["choice_tr"]
    noul_tgt_all = torch.tensor([x[2] for x in ex_noul], dtype=torch.float32, device=device) if ex_noul else None

    net.train()
    for step in range(steps):
        opt.zero_grad(set_to_none=True)
        cx, csv, ctv, cmk, slices, cur = [], [], [], [], {}, 0

        def push_tr(name: str, idx_cpu: torch.Tensor):
            nonlocal cur
            g = idx_cpu.to(device)
            n = int(g.shape[0])
            slices[name] = (cur, cur + n)
            cx.append(tr_x[g])
            csv.append(tr_sv[g])
            ctv.append(tr_tv[g])
            cmk.append(tr_mk[g])
            cur += n

        def push_ex(name: str, idx_cpu: torch.Tensor):
            nonlocal cur
            g = idx_cpu.to(device)
            n = int(g.shape[0])
            slices[name] = (cur, cur + n)
            cx.append(ex_x[g])
            csv.append(ex_sv[g])
            ctv.append(ex_tv[g])
            cmk.append(ex_mk[g])
            cur += n

        p_sel = data_idx.pools[int(rng.choice(len(data_idx.pools), p=data_idx.pool_probs))]
        q_pick = rng.integers(0, len(p_sel["q_idx"]), size=32)
        q_b_cpu = torch.from_numpy(p_sel["q_idx"][q_pick])
        push_tr("cq", q_b_cpu)
        cg_idx = torch.from_numpy(p_sel["g_idx"][q_pick]).to(device)
        c_cpu = p_sel["para_idx_cpu"] if (step % 3 == 1) else p_sel["prim_idx_cpu"]
        push_tr("cand", c_cpu)

        pa_pos_h = rng.integers(0, len(data_idx.pa_pos_hi), size=10)
        pa_pos_s = rng.integers(0, len(data_idx.pa_pos), size=10)
        live_pos = np.stack([q_b_cpu[:12].numpy(), c_cpu[cg_idx[:12].cpu()].numpy()], axis=1)
        pa_hard_p = rng.integers(0, len(data_idx.pa_neg_hard), size=14)
        pa_ood_p = rng.integers(0, len(data_idx.pa_neg_ood), size=10)
        miss_q_l, miss_c_l = [], []
        for _ in range(8):
            pa = data_idx.pools[int(rng.choice(len(data_idx.pools), p=data_idx.pool_probs))]
            pb = data_idx.pools[int(rng.integers(0, len(data_idx.pools)))]
            if pa["name"] == pb["name"] and len(data_idx.pools) > 1:
                pb = data_idx.pools[(data_idx.pools.index(pb) + 1) % len(data_idx.pools)]
            miss_q_l.append(int(pa["q_idx"][int(rng.integers(0, len(pa["q_idx"])))]))
            miss_c_l.append(int(pb["prim_idx_cpu"].numpy()[int(rng.integers(0, len(pb["prim_idx_cpu"])))]))
        live_miss = np.stack([np.array(miss_q_l, dtype=np.int64), np.array(miss_c_l, dtype=np.int64)], axis=1)
        pa_st = np.concatenate([data_idx.pa_pos_hi[pa_pos_h], data_idx.pa_pos[pa_pos_s], live_pos, data_idx.pa_neg_hard[pa_hard_p], data_idx.pa_neg_ood[pa_ood_p], live_miss], axis=0)
        push_tr("paq", torch.from_numpy(pa_st[:, 0]))
        push_tr("pac", torch.from_numpy(pa_st[:, 1]))

        nq_p, np_p, nt_p = [], [], []
        for cls_i in range(3):
            for b_arr in (data_idx.noul_hi_buckets[cls_i], data_idx.noul_en_buckets[cls_i], data_idx.noul_pt_buckets[cls_i]):
                bsi, bpi, bsoft = b_arr
                pk = rng.integers(0, len(bsi), size=8)
                nq_p.append(bsi[pk])
                np_p.append(bpi[pk])
                nt_p.append(bsoft[pk])
        push_tr("nq", torch.from_numpy(np.concatenate(nq_p)))
        push_tr("np", torch.from_numpy(np.concatenate(np_p)))
        n_targets = torch.from_numpy(np.concatenate(nt_p, axis=0)).to(device)

        if ex_noul:
            epk = rng.integers(0, len(ex_noul), size=min(16, len(ex_noul)))
            push_ex("ex_nq", torch.tensor([ex_noul[int(i)][0] for i in epk], dtype=torch.long))
            push_ex("ex_np", torch.tensor([ex_noul[int(i)][1] for i in epk], dtype=torch.long))
            ex_n_targets = noul_tgt_all[torch.from_numpy(epk).to(device)]

        sts_pk = rng.integers(0, len(data_idx.sts_a), size=16)
        push_tr("sa", torch.from_numpy(data_idx.sts_a[sts_pk]))
        push_tr("sb", torch.from_numpy(data_idx.sts_b[sts_pk]))
        sy_tgt = data_idx.sts_y[sts_pk]

        sg_pick = rng.integers(0, len(data_idx.score_groups), size=4)
        sq_i, sl_i, sc_g, sc_n, g_sz = [], [], [], [], []
        for gi in sg_pick:
            qi, lva, gl, gn = data_idx.score_groups[int(gi)]
            sq_i.append(qi)
            sl_i.append(lva)
            sc_g.append(gl)
            sc_n.append(gn)
            g_sz.append(len(lva))
        push_tr("gq", torch.cat([torch.full((g_sz[k],), sq_i[k], dtype=torch.long) for k in range(len(sg_pick))]))
        push_tr("gl", torch.cat([torch.from_numpy(sl_i[k]) for k in range(len(sg_pick))]))

        if ex_score:
            esg = rng.integers(0, len(ex_score), size=min(6, len(ex_score)))
            eq_i, el_i, ec_g, ec_n, eg_sz = [], [], [], [], []
            for gi in esg:
                qi, lva, gl, gn = ex_score[int(gi)]
                eq_i.append(qi)
                el_i.append(lva)
                ec_g.append(gl)
                ec_n.append(gn)
                eg_sz.append(len(lva))
            push_ex("ex_gq", torch.cat([torch.full((eg_sz[k],), eq_i[k], dtype=torch.long) for k in range(len(esg))]))
            push_ex("ex_gl", torch.cat([torch.from_numpy(el_i[k]) for k in range(len(esg))]))

        if ex_choice:
            ec_q, ec_cands, ec_gold = ex_choice[int(rng.integers(0, len(ex_choice)))]
            push_ex("ex_cq", torch.tensor([ec_q], dtype=torch.long))
            push_ex("ex_cand", torch.from_numpy(ec_cands))

        with torch.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
            cat_raw = torch.cat(cx, dim=0).float()
            cat_x_ch = F.dropout(cat_raw, p=0.14, training=True)
            cat_x_nl = F.dropout(cat_raw, p=0.05, training=True)
            cat_sv = torch.cat(csv, dim=0)
            cat_tv = torch.cat(ctv, dim=0).float()
            cat_mk = torch.cat(cmk, dim=0)
            mf = cat_mk.float().unsqueeze(-1)
            all_xv = net.xa_proj(cat_x_ch) * mf
            all_nxv = (net.noul_xa_proj(cat_x_nl) * mf) if net.noul_xa_proj is not None else all_xv

            def take(name: str):
                s0, s1 = slices[name]
                return cat_sv[s0:s1], cat_tv[s0:s1], all_xv[s0:s1], cat_mk[s0:s1]

            def take_noul(name: str):
                s0, s1 = slices[name]
                return cat_sv[s0:s1], cat_tv[s0:s1], all_nxv[s0:s1], cat_mk[s0:s1]

            loss = net.head_choice.bias * 0.0

            q_sv, _, q_xv, q_mk = take("cq")
            c_sv, _, c_xv, c_mk = take("cand")
            with torch.no_grad():
                q_sv_c = F.normalize(q_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                c_sv_c = F.normalize(c_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                cos_mat = q_sv_c @ c_sv_c.t()
                cos_mat[torch.arange(len(cg_idx), device=device), cg_idx] = -99.0
                k_hard_n = min(15, c_sv.shape[0] - 1)
                hard_cols = torch.topk(cos_mat, k=k_hard_n, dim=-1).indices
                cand_sub = torch.cat([cg_idx.unsqueeze(1), hard_cols], dim=1)
                e5_sub = (data_idx.e5_cent_norm[q_b_cpu.to(device)].unsqueeze(1) * data_idx.e5_cent_norm[c_cpu.to(device)][cand_sub]).sum(dim=-1)

            b_c, kh = cand_sub.shape
            sub_c_mk = c_mk[cand_sub.reshape(-1)]
            ch_log, pa_sub_log, _, _ = net.cross_attend_batch(
                q_xv.unsqueeze(1).expand(-1, kh, -1, -1).reshape(b_c * kh, MAX_SEQ_LEN, -1),
                q_mk.unsqueeze(1).expand(-1, kh, -1).reshape(b_c * kh, MAX_SEQ_LEN),
                c_xv[cand_sub.reshape(-1)], sub_c_mk, hc_drop=0.10, use_noul_branch=False, detach_pair_app=False,
            )
            ch_mat = ch_log.view(b_c, kh)
            l_ce_cross = F.cross_entropy(ch_mat, torch.zeros(b_c, dtype=torch.long, device=device), label_smoothing=0.06)
            l_esim_e5_hard = F.kl_div(F.log_softmax(ch_mat, dim=-1), F.softmax(e5_sub / 0.04, dim=-1), reduction="batchmean")
            l_choice = 0.60 * l_ce_cross + 0.90 * l_esim_e5_hard
            if "ex_cq" in slices:
                _, _, eq_x, eq_m = take("ex_cq")
                _, _, ec_x, ec_m = take("ex_cand")
                kc = ec_s = ec_x.shape[0]
                ech, _, _, _ = net.cross_attend_batch(eq_x.expand(kc, -1, -1), eq_m.expand(kc, -1), ec_x, ec_m, hc_drop=0.08, use_noul_branch=False)
                l_choice = l_choice + 0.30 * F.cross_entropy(ech.unsqueeze(0), torch.tensor([ec_gold], device=device))
            loss = loss + 1.15 * l_choice

            _, _, pax_q, pam_q = take("paq")
            _, _, pax_c, pam_c = take("pac")
            _, pa_log, _, _ = net.cross_attend_batch(pax_q, pam_q, pax_c, pam_c, hc_drop=0.08, use_noul_branch=False, detach_pair_app=False)
            pa_tgt = torch.tensor([0.96] * 32 + [0.02] * 32, dtype=torch.float32, device=device)
            l_pa = F.binary_cross_entropy_with_logits(pa_log, pa_tgt, weight=torch.tensor([0.85] * 32 + [1.45] * 32, dtype=torch.float32, device=device))
            # Suppress top-K false positives explicitly using hardest same-domain negative siblings from cand_sub!
            pa_sub_mat = pa_sub_log.view(b_c, kh)
            l_pa_hard_neg = F.binary_cross_entropy_with_logits(
                pa_sub_mat[:, 1:min(13, kh)].reshape(-1),
                torch.full((b_c * min(12, kh - 1),), 0.015, device=device),
            )
            l_pa = 0.55 * l_pa + 0.45 * l_pa_hard_neg
            loss = loss + 1.40 * l_pa

            _, _, nx_s, nm_s = take_noul("nq")
            _, _, nx_p, nm_p = take_noul("np")
            _, _, nli_l, _ = net.cross_attend_batch(nx_s, nm_s, nx_p, nm_p, hc_drop=0.08, use_noul_branch=True)
            l_noul = F.kl_div(F.log_softmax(nli_l, dim=-1), n_targets, reduction="batchmean")
            if "ex_nq" in slices:
                _, _, enx_s, enm_s = take_noul("ex_nq")
                _, _, enx_p, enm_p = take_noul("ex_np")
                _, _, enli_l, _ = net.cross_attend_batch(enx_s, enm_s, enx_p, enm_p, hc_drop=0.06, use_noul_branch=True)
                l_noul = 0.60 * l_noul + 0.40 * F.kl_div(F.log_softmax(enli_l, dim=-1), ex_n_targets, reduction="batchmean")
            loss = loss + 2.50 * l_noul

            sa_sv, _, sa_xv, sa_mk = take_noul("sa")
            sb_sv, _, sb_xv, sb_mk = take_noul("sb")
            _, _, _, st_log = net.cross_attend_batch(sa_xv, sa_mk, sb_xv, sb_mk, hc_drop=0.04, use_noul_branch=True)
            with torch.no_grad():
                def _ref_nx(name: str):
                    s0, s1 = slices[name]
                    x_raw = cat_raw[s0:s1]
                    m_r = cat_mk[s0:s1]
                    xr = (ref_net.noul_xa_proj(x_raw) if ref_net.noul_xa_proj is not None else ref_net.xa_proj(x_raw)) * m_r.float().unsqueeze(-1)
                    return xr, m_r
                rsa_x, rsa_m = _ref_nx("sa")
                rsb_x, rsb_m = _ref_nx("sb")
                _, _, _, st_ref = ref_net.cross_attend_batch(rsa_x, rsa_m, rsb_x, rsb_m, use_noul_branch=True)
            s_cos = ((sa_sv * sb_sv).sum(dim=-1) + 0.1).clamp(0.0, 1.0)
            l_sts = 0.65 * F.smooth_l1_loss(0.65 * torch.sigmoid(st_log) + 0.35 * s_cos, sy_tgt) + 0.35 * F.mse_loss(st_log, st_ref)

            def _rub_loss(gq_n, gl_n, g_sz_list, gold_l, norm_l):
                gq_sv, gq_tv, gq_xv, gq_mk = take_noul(gq_n)
                gl_sv, gl_tv, gl_xv, gl_mk = take_noul(gl_n)
                mq2l, ml2q = v96.maxsim_matrix(gq_tv, gq_mk, gl_tv, gl_mk)
                _, _, g_nli, g_sl = net.cross_attend_batch(gq_xv, gq_mk, gl_xv, gl_mk, hc_drop=0.04, use_noul_branch=True)
                with torch.no_grad():
                    rgq_x, rgq_m = _ref_nx(gq_n)
                    rgl_x, rgl_m = _ref_nx(gl_n)
                    _, _, _, g_sl_ref = ref_net.cross_attend_batch(rgq_x, rgq_m, rgl_x, rgl_m, use_noul_branch=True)
                g_pn = torch.softmax(g_nli, dim=-1)
                comb = (2.4 * (gq_sv * gl_sv).sum(dim=-1) + 1.3 * mq2l + 0.9 * ml2q + 1.4 * g_sl + 0.7 * (g_pn[:, 0] - g_pn[:, 2])) / 0.40
                lr_v, off = torch.tensor(0.0, device=device), 0
                for k, sz in enumerate(g_sz_list):
                    sl_l = comb[off : off + sz]
                    lr_v = lr_v + F.cross_entropy(sl_l.unsqueeze(0), torch.tensor([gold_l[k]], device=device))
                    pr = torch.softmax(sl_l, dim=0)
                    pos = torch.linspace(0.0, 1.0, sz, device=device, dtype=pr.dtype)
                    lr_v = lr_v + 1.15 * F.smooth_l1_loss((pr * pos).sum(), torch.tensor(norm_l[k], device=device, dtype=pr.dtype))
                    off += sz
                return 0.30 * (lr_v / max(1, len(g_sz_list))) + 0.70 * F.mse_loss(g_sl, g_sl_ref)

            l_rub = _rub_loss("gq", "gl", g_sz, sc_g, sc_n)
            if "ex_gq" in slices:
                l_rub = 0.60 * l_rub + 0.40 * _rub_loss("ex_gq", "ex_gl", eg_sz, ec_g, ec_n)
            l_anchor = (
                0.035 * sum(((p.float() - p0.float()) ** 2).sum() for p, p0 in anchor_ch)
                + 0.002 * sum(((p.float() - p0.float()) ** 2).sum() for p, p0 in anchor_pa)
                + 0.008 * sum(((p.float() - p0.float()) ** 2).sum() for p, p0 in anchor_nl)
            )
            loss = loss + 1.10 * (0.55 * l_sts + 0.95 * l_rub) + l_anchor

        if not torch.isfinite(loss):
            nan_steps += 1
            continue
        loss.backward()
        torch.nn.utils.clip_grad_norm_([p for p in net.parameters() if p.requires_grad], 1.0)
        opt.step()
        sched.step()
        if (step + 1) % 200 == 0 or step == steps - 1:
            print(f"  [{tag_name}] step={step+1}/{steps} loss={float(loss.item()):.3f} ch={float(l_choice.item()):.3f} pa={float(l_pa.item()):.3f} nl={float(l_noul.item()):.3f} rub={float(l_rub.item()):.3f}", flush=True)

    train_s = time.perf_counter() - t0
    peak_vram = (torch.cuda.max_memory_allocated(device) / (1024 * 1024)) if device.type == "cuda" else 0.0
    del tr_x, tr_sv, tr_tv, tr_mk, ex_x, ex_sv, ex_tv, ex_mk, ref_net
    if device.type == "cuda":
        torch.cuda.empty_cache()

    qnet = v96.AlrV96Net(cfg, e5_subword_init).to(device)
    v96.apply_quantized_weights_copy(net, qnet)
    cal_res = calibrate_v98_joint_disjoint(qnet, tok, cfg, data_idx.texts, cal_bundle, device, max_mfar_target)
    f_bytes, cal_sum = v96.export_model_alrsr1(qnet, tok, cfg, cal_res, out_path, train_pairs=len(data_idx.texts))
    print(f"  -> Exported {out_path.name} ({f_bytes/(1024*1024):.2f} MiB) in {train_s:.1f}s | peak_vram={peak_vram:.1f} MiB | cal={cal_sum}", flush=True)

    del net, qnet
    if device.type == "cuda":
        torch.cuda.empty_cache()
    return {
        "name": tag_name,
        "base_alrsr1": str(base_alrsr1.relative_to(ROOT)).replace("\\", "/"),
        "artifact_path": str(out_path.relative_to(ROOT)).replace("\\", "/"),
        "artifact_bytes": f_bytes,
        "train_seconds": round(train_s, 2),
        "peak_vram_mib": round(peak_vram, 2),
        "nan_steps": nan_steps,
        "cal_summary": cal_sum,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--steps", type=int, default=600)
    parser.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    parser.add_argument("--precision", choices=["bf16", "fp32"], default="bf16")
    parser.add_argument("--include-p5m", action="store_true")
    parser.add_argument("--include-seeds", action="store_true")
    args = parser.parse_args()

    device = torch.device("cuda" if (args.device == "auto" and torch.cuda.is_available()) else ("cpu" if args.device == "auto" else args.device))
    use_bf16 = args.precision == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()
    torch.set_num_threads(min(8, max(2, (os.cpu_count() or 8) // 2)))
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    MODELS_V98_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    print(f"ALR V9.8 Cached-Stage1 Refine & Calibrate | device={device} | bf16={use_bf16} | steps={args.steps}", flush=True)
    train_bundle = json.loads((CACHE_DIR / "v9_6_train_bundle_v2.json").read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE_DIR / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(CACHE_DIR / "v9_6_train_e5_embs_v2.npy")
    sub_npz = np.load(CACHE_DIR / "v9_5_e5_subword_init.npz")
    all_texts = [k for k, _ in sorted(train_bundle["text_to_idx"].items(), key=lambda kv: kv[1])]

    jobs = [(ROOT / "data/models/v9_7/v97_primary_seed11.alrsr1", OUT_DIR / "v98_primary_seed11.alrsr1", "v98_primary_seed11", 11, args.steps, 0.055, 24576)]
    if args.include_seeds:
        for sd in (23, 37, 51, 71):
            p = ROOT / f"data/models/v9_7/v97_primary_seed{sd}.alrsr1"
            if p.exists():
                jobs.append((p, OUT_DIR / f"v98_primary_seed{sd}.alrsr1", f"v98_primary_seed{sd}", sd, max(350, args.steps // 2), 0.055, 24576))
    if args.include_p5m:
        p5 = ROOT / "data/models/v9_7/v97_pareto_p5m_seed11.alrsr1"
        if p5.exists():
            jobs.append((p5, OUT_DIR / "v98_pareto_p5m_seed11.alrsr1", "v98_pareto_p5m_seed11", 11, max(400, args.steps - 150), 0.055, 16384))

    cache_v = {}
    runs = []
    for base_p, out_p, tag, sd, st, mfar, vsz in jobs:
        if vsz not in cache_v:
            sp_path = CACHE_DIR / f"v9_5_sp_vocab_{vsz}.json"
            tok_raw = v96.UnigramViterbiFast(sp_path)
            tok_warm, hit, ms = v97.build_warm_tokenizer(tok_raw, all_texts)
            print(f"[vocab={vsz}] pretok hit={hit} ms={ms}", flush=True)
            didx = v96.V96DataIndex(train_bundle, e5_embs, tok_warm, device)
            v97.enhance_v97_data_index(didx, train_bundle, tok_warm, device)
            extra_tr = load_extra_train_supervision(tok_warm, device)
            e5_init = sub_npz[f"emb_{vsz}"].astype(np.float32)
            cache_v[vsz] = (didx, tok_warm, extra_tr, e5_init)
        didx, tok_warm, extra_tr, e5_init = cache_v[vsz]
        runs.append(refine_and_export(base_p, out_p, tag, st, sd, mfar, didx, extra_tr, e5_init, tok_warm, cal_bundle, device, use_bf16))

    pri_src = OUT_DIR / "v98_primary_seed11.alrsr1"
    pri_dst = MODELS_V98_DIR / "v9_8_primary.alrsr1"
    pri_dst.write_bytes(pri_src.read_bytes())

    summary = {
        "schema": 1,
        "device": torch.cuda.get_device_name(device) if device.type == "cuda" else "CPU",
        "bf16": use_bf16,
        "runs": runs,
    }
    (AUDIT_DIR / "v9.8-train-runs.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    print("V9.8 GPU refinement & calibration complete.")


if __name__ == "__main__":
    main()
