#!/usr/bin/env python3
"""
ALR V9.7 GPU-Accelerated Multi-Task Trainer & Pareto Calibrator (`ALRSR1`).

Permanent CPU/GPU separation (AGENTS.md §3.1):
- Runs offline training & distillation on CUDA (`bf16`/`fp32+tf32`) or CPU fallback.
- Exports purely quantized INT8 + float32-bias `.alrsr1` artifacts for 100% pure-Rust
  CPU production execution with zero PyTorch/CUDA/ONNX runtime dependencies.

Key V9.7 improvements over V9.6 (`v9_6_train_pytorch.py`):
1. Warm pre-tokenization cache (`data/cache/v9_7/pretok_*.npz`) eliminating ~6s Python Viterbi
   startup overhead per run while preserving deterministic token IDs.
2. Live same-pool hard-sibling negative mining + pairwise margin loss on `head_pair_app`,
   eliminating Banking77/CLINC missing-candidate OOS false-accept inflation.
3. Balanced CLINC150 / Banking77 / meta-pool / cross-domain Choice batches with `k_hard=15`
   and Stage-2 `rank_weights[4]` (`pair_app`) + `rerank_top_k=14` search.
4. Question-to-declarative normalization & balanced NLI sampling (capping template
   `v96_dec_flip_con` skew) aligned cleanly with Rust `noul_v93.rs`.
5. Multi-domain Pareto Choice calibration on `cal_bundle` maximizing macro ID CR across
   Banking77, CLINC150, and Transfer under explicit per-tier `max_mfar` bounds.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import random
import re
import sys
import time
from dataclasses import asdict
from pathlib import Path

import numpy as np
import torch
import torch.nn.functional as F

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import v9_6_train_pytorch as v96

ROOT = v96.ROOT
CACHE_DIR = ROOT / "data" / "cache"
CACHE_V97_DIR = CACHE_DIR / "v9_7"
OUT_DIR = ROOT / "data" / "models" / "v9_7"
AUDIT_DIR = ROOT / "data" / "audit" / "v9"
MAX_SEQ_LEN = v96.MAX_SEQ_LEN
SENT_DIM = v96.SENT_DIM


def strip_qmark_decl(text: str) -> str:
    """Mirror Rust `question_to_declarative_clause` normalization for NLI alignment."""
    s = " ".join(text.strip().split())
    if not s.endswith("?"):
        return s
    core = s[:-1].strip()
    low = core.lower()
    for pref in ("is ", "are ", "was ", "were ", "did ", "do ", "does ", "has ", "have ", "can ", "will "):
        if low.startswith(pref):
            rest = core[len(pref) :].strip()
            if rest:
                return rest + "."
    return core + "."


def build_warm_tokenizer(tok: v96.UnigramViterbiFast, texts: list[str]) -> tuple[v96.UnigramViterbiFast, bool, float]:
    """Use `data/cache/v9_7/pretok_*.npz` when warm; build & cache on miss."""
    CACHE_V97_DIR.mkdir(parents=True, exist_ok=True)
    h = hashlib.sha256()
    h.update(f"{len(tok.pieces)}|{MAX_SEQ_LEN}|{len(texts)}|".encode("utf-8"))
    if texts:
        h.update(texts[0].encode("utf-8"))
        h.update(b"|")
        h.update(texts[-1].encode("utf-8"))
    cache_path = CACHE_V97_DIR / f"pretok_{h.hexdigest()[:16]}.npz"
    t0 = time.perf_counter()
    cache_hit = False
    lookup: dict[str, tuple[list[int], int]] = {}

    if cache_path.exists():
        data = np.load(cache_path, allow_pickle=False)
        if int(data["ids"].shape[0]) == len(texts) and int(data["ids"].shape[1]) == MAX_SEQ_LEN:
            ids_arr = data["ids"]
            lens_arr = data["lens"]
            for i, t in enumerate(texts):
                lookup[t] = (ids_arr[i].tolist(), int(lens_arr[i]))
            cache_hit = True
    if not cache_hit:
        ids_mat = np.ones((len(texts), MAX_SEQ_LEN), dtype=np.int32)
        lens_vec = np.zeros(len(texts), dtype=np.int32)
        orig_encode = tok.encode_wrapped
        for i, t in enumerate(texts):
            p_ids, sl = orig_encode(t, MAX_SEQ_LEN)
            ids_mat[i, :] = p_ids
            lens_vec[i] = sl
            lookup[t] = (p_ids, sl)
        np.savez_compressed(cache_path, ids=ids_mat, lens=lens_vec)

    orig_encode = tok.encode_wrapped

    class CachedTokenizer:
        def __init__(self, inner: v96.UnigramViterbiFast, lut: dict[str, tuple[list[int], int]]):
            self.inner = inner
            self.lut = lut
            self.unk_id = inner.unk_id
            self.pieces = inner.pieces
            self.scores = inner.scores

        def encode_wrapped(self, text: str, max_len: int = MAX_SEQ_LEN) -> tuple[list[int], int]:
            if max_len == MAX_SEQ_LEN:
                cached = self.lut.get(text)
                if cached is not None:
                    return cached
            return orig_encode(text, max_len)

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    return CachedTokenizer(tok, lookup), cache_hit, round(elapsed_ms, 2)


def enhance_v97_data_index(data_idx: v96.V96DataIndex, _train_bundle: dict, _tok_wrap, _device: torch.device) -> None:
    """Apply V9.7 balanced Choice pool sampling while preserving teacher-distilled Noul buckets."""
    new_probs = []
    for p in data_idx.pools:
        nm = p["name"]
        if nm == "clinc150_tr":
            new_probs.append(30.0)
        elif nm == "banking77_tr":
            new_probs.append(16.0)
        elif nm.startswith("v96_"):
            new_probs.append(6.0 if "comp" in nm else 4.8)
        elif nm.startswith("v95_") or nm.startswith("v91_") or nm.startswith("v93_"):
            new_probs.append(3.2)
        else:
            new_probs.append(0.30)
    s_p = sum(new_probs)
    data_idx.pool_probs = [x / s_p for x in new_probs]


def calibrate_v97_choice_and_noul(
    qnet: v96.AlrV96Net,
    tok,
    cfg: v96.RunConfig,
    train_texts: list[str],
    cal_bundle: dict,
    device: torch.device,
    max_mfar_target: float,
) -> dict:
    """Start from canonical schema (`calibrate_quantized_model`) then upgrade Choice rank & Pareto gate."""
    base_cal = v96.calibrate_quantized_model(qnet, tok, cfg, train_texts, cal_bundle, device)
    sent_mean = np.array(base_cal["v96_gate"]["sent_mean"], dtype=np.float32)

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

    # Rebuild cal episodes tagged by pool domain so CLINC + Banking + Transfer calibrate in balance
    episodes = []
    all_cal_cands: list[tuple[str, str]] = []
    for pname, pool in cal_bundle["cal_pools"].items():
        cands = [(c["label"], c["primary"]) for c in pool["candidates"]]
        all_cal_cands.extend(cands)
        dom = "banking" if "banking" in pname else ("clinc" if "clinc" in pname else "transfer")
        for q in pool["queries"]:
            ql = q.get("label")
            miss = bool(q.get("missing_expected", False)) or ql is None or ql == "__missing__"
            episodes.append({"text": q["text"], "cands": cands, "gold_lbl": None if miss else ql, "missing": miss, "dom": dom})
        # Synthesize strict in-domain leave-out missing-sibling episodes from banking77_cal
        # (holds out 5 classes & keeps ONLY remaining 10 banking77_cal classes for authentic hardness!)
        if dom == "banking" and len(cands) >= 12:
            kept_bank = cands[:-5]
            held_labels = {lbl for lbl, _ in cands[-5:]}
            bank_miss_cnt = 0
            for q in pool["queries"]:
                if q.get("label") in held_labels and bank_miss_cnt < 55:
                    episodes.append({"text": q["text"], "cands": kept_bank, "gold_lbl": None, "missing": True, "dom": "banking"})
                    bank_miss_cnt += 1
    for row in cal_bundle.get("v95_cal_rows", []) + cal_bundle.get("v96_cal_rows", []) + cal_bundle.get("multi_k_cal_rows", []):
        cands = [(c["label"], c.get("description") or c.get("primary") or c["label"]) for c in row["candidates"]]
        miss = bool(row.get("missing_expected", False)) or row.get("label") in (None, "__missing__")
        episodes.append({"text": row["text"], "cands": cands, "gold_lbl": None if miss else row["label"], "missing": miss, "dom": "transfer"})

    rng_cal = np.random.default_rng(cfg.seed + 1909)
    dedup_cands = []
    seen_cd = set()
    for lbl, dsc in all_cal_cands:
        if dsc not in seen_cd:
            seen_cd.add(dsc)
            dedup_cands.append((lbl, dsc))
    miss_eps = [ep for ep in episodes if ep["missing"]]
    id_eps = [ep for ep in episodes if not ep["missing"]]
    for mi in range(min(48, len(miss_eps))):
        src_ep = miss_eps[(mi * 7) % len(miss_eps)]
        k_tgt = (80, 120, 150)[mi % 3]
        base_set = {d for _, d in src_ep["cands"]}
        big_cands = list(src_ep["cands"])
        for di in rng_cal.permutation(len(dedup_cands)):
            cand_p = dedup_cands[int(di)]
            if cand_p[1] not in base_set:
                base_set.add(cand_p[1])
                big_cands.append((f"dk_{len(big_cands)}_{cand_p[0]}", cand_p[1]))
            if len(big_cands) >= k_tgt:
                break
        episodes.append({"text": src_ep["text"], "cands": big_cands, "gold_lbl": None, "missing": True, "dom": "bigk"})
    for ii in range(min(48, len(id_eps))):
        src_ep = id_eps[(ii * 11) % len(id_eps)]
        k_tgt = (80, 120, 150)[ii % 3]
        base_set = {d for _, d in src_ep["cands"]}
        big_cands = list(src_ep["cands"])
        for di in rng_cal.permutation(len(dedup_cands)):
            cand_p = dedup_cands[int(di)]
            if cand_p[1] not in base_set:
                base_set.add(cand_p[1])
                big_cands.append((f"dk_{len(big_cands)}_{cand_p[0]}", cand_p[1]))
            if len(big_cands) >= k_tgt:
                break
        episodes.append({"text": src_ep["text"], "cands": big_cands, "gold_lbl": src_ep["gold_lbl"], "missing": False, "dom": "bigk"})

    cal_strings = []
    for ep in episodes:
        cal_strings.append(ep["text"])
        for _, d in ep["cands"]:
            cal_strings.append(d)
    nx_map: dict = {}
    enc_map = v96.encode_strings_eval(qnet, tok, cal_strings, device, noul_xa_out=nx_map)

    def run_cross_pairs(pairs: list[tuple[str, str]]):
        xd = cfg.cross_dim
        cl_out, pa_out, nl_out = [], [], []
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
                    _, _, xa1, l1 = enc_map[ta]
                    _, _, xa2, l2 = enc_map[tb]
                    xa_a[j, :l1] = torch.from_numpy(xa1).to(device)
                    xa_b[j, :l2] = torch.from_numpy(xa2).to(device)
                    m_a[j, :l1] = True
                    m_b[j, :l2] = True
                c_l, p_l, n_l, _ = qnet.cross_attend_batch(xa_a, m_a, xa_b, m_b, use_noul_branch=False)
                if qnet.noul_esim_lin is not None:
                    nxa_a = torch.zeros((bs, la_max, xd), dtype=torch.float32, device=device)
                    nxa_b = torch.zeros((bs, lb_max, xd), dtype=torch.float32, device=device)
                    for j, (ta, tb) in enumerate(chunk):
                        _, _, _, l1 = enc_map[ta]
                        _, _, _, l2 = enc_map[tb]
                        nxa_a[j, :l1] = torch.from_numpy(nx_map[ta]).to(device)
                        nxa_b[j, :l2] = torch.from_numpy(nx_map[tb]).to(device)
                    _, _, n_l, _ = qnet.cross_attend_batch(nxa_a, m_a, nxa_b, m_b, use_noul_branch=True)
                cl_out.append(c_l.cpu().numpy())
                pa_out.append(p_l.cpu().numpy())
                nl_out.append(torch.softmax(n_l, dim=-1).cpu().numpy())
        return np.concatenate(cl_out), np.concatenate(pa_out), np.concatenate(nl_out)

    rerank_k = 14
    rerank_k_pre = 20
    ep_cache = []
    cross_pairs_all = []
    ep_shortlists = []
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
        order = np.argsort(-(1.2 * cos_cc + 0.35 * ms_q2c + 0.20 * ms_c2q))
        tk_pre = min(rerank_k_pre, len(c_descs))
        ep_shortlists.append(order[:tk_pre])
        for ci in order[:tk_pre]:
            cross_pairs_all.append((ep["text"], c_descs[int(ci)]))
        ep_cache.append({
            "cos384": cos384,
            "cos_cc": cos_cc,
            "ms_q2c": ms_q2c,
            "ms_c2q": ms_c2q,
            "cands": ep["cands"],
            "gold_lbl": ep["gold_lbl"],
            "missing": ep["missing"],
            "dom": ep["dom"],
        })

    c_logs, pa_logs, nli_ps = run_cross_pairs(cross_pairs_all)
    ptr = 0
    for ep_i, ep_d in enumerate(ep_cache):
        sl = ep_shortlists[ep_i]
        tk = len(sl)
        ep_d["short_idx"] = sl[: min(rerank_k, tk)]
        ep_d["cross_map"] = {int(sl[j]): (float(c_logs[ptr + j]), float(pa_logs[ptr + j]), nli_ps[ptr + j]) for j in range(tk)}
        ptr += tk

    # Search rank_weights[5] INCLUDING w4 (pair_app_sig) without noisy MaxSim over-weighting
    best_wr = [1.35, 0.0, 0.0, 0.45, 0.25]
    best_macro_acc = -1.0
    for w0 in (1.0, 1.35):
        for w12 in (0.0, 0.08):
            for w3 in (0.45, 0.65, 0.90):
                for w4 in (0.0, 0.25, 0.50):
                    cand_wr = [w0, w12, w12 * 0.7, w3, w4]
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
                    accs = [ok / max(1, tot) for ok, tot in by_dom.values() if tot > 0]
                    macro = sum(accs) / max(1, len(accs)) - 1e-4 * abs(w4 - 0.3)
                    if macro > best_macro_acc:
                        best_macro_acc = macro
                        best_wr = cand_wr

    base_cal["choice_gate"]["rank_weights"] = [float(x) for x in best_wr]
    base_cal["choice_gate"]["rerank_top_k"] = rerank_k
    score_temp = float(base_cal["choice_gate"].get("score_temp", 0.22))

    # Build exact 12-feature V96/V97 calibration matrix with balanced domain weights
    feats = []
    ys = []
    doms = []
    miss_flags = []
    pair_apps = []
    cos_ccs = []
    ms_q2cs = []

    for ep_d in ep_cache:
        fast = best_wr[0] * ep_d["cos_cc"] + best_wr[1] * ep_d["ms_q2c"] + best_wr[2] * ep_d["ms_c2q"]
        order1 = np.argsort(-fast)
        tk = min(rerank_k, len(ep_d["cands"]))
        sl = order1[:tk]
        c_vals, pa_vals, nli_list = [], [], []
        for ci in sl:
            c_l, p_l, n_p = ep_d["cross_map"].get(int(ci), ep_d["cross_map"][int(ep_d["short_idx"][0])])
            c_vals.append(c_l)
            pa_vals.append(p_l)
            nli_list.append(n_p)
        c_mean = float(np.mean(c_vals))
        fin_sub = []
        for j, ci in enumerate(sl):
            pa_sig = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, pa_vals[j]))))
            fin_sub.append((
                best_wr[0] * ep_d["cos_cc"][int(ci)]
                + best_wr[1] * ep_d["ms_q2c"][int(ci)]
                + best_wr[2] * ep_d["ms_c2q"][int(ci)]
                + best_wr[3] * (1.0 / (1.0 + math.exp(-(c_vals[j] - c_mean))))
                + best_wr[4] * pa_sig,
                int(ci),
                c_vals[j],
                pa_vals[j],
                nli_list[j],
            ))
        fin_sub.sort(key=lambda x: x[0], reverse=True)
        # Recompute pool softmax cleanly matching Rust
        fin_all = fast.copy()
        for f_val, ci, _, _, _ in fin_sub:
            fin_all[ci] = f_val
        k_f = float(len(ep_d["cands"]))
        max_l = float(np.max(fin_all))
        probs = np.exp((fin_all - max_l) / max(0.05, score_temp))
        probs = probs / max(1e-12, float(probs.sum()))

        _, c1_idx, cl1, pl1, np1 = fin_sub[0]
        p1 = float(probs[c1_idx])
        pa1 = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, pl1))))
        if len(fin_sub) > 1:
            _, _, _, pl2, _ = fin_sub[1]
            pa2 = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, pl2))))
            margin_pa = max(-0.5, min(1.0, pa1 - pa2))
            _, c2_idx, _, _, _ = fin_sub[1]
            margin_cc = max(0.0, float(ep_d["cos_cc"][c1_idx] - ep_d["cos_cc"][c2_idx]))
        else:
            margin_pa = pa1 * 0.5
            margin_cc = max(0.0, float(ep_d["cos_cc"][c1_idx]))

        cc_mean = float(np.mean(ep_d["cos_cc"]))
        cc_std = max(0.04, float(np.std(ep_d["cos_cc"])))
        z_cc = max(-2.0, min(6.0, float(ep_d["cos_cc"][c1_idx] - cc_mean) / cc_std))
        k_damped_z = z_cc * ((k_f - 1.0) / (k_f + 2.0))
        k_excess = max(0.0, min(1.0, math.log(max(1e-6, p1 * k_f)) / 5.5))
        f96 = [
            float(ep_d["cos_cc"][c1_idx]),
            float(ep_d["cos384"][c1_idx]),
            float(ep_d["ms_q2c"][c1_idx]),
            float(ep_d["ms_c2q"][c1_idx]),
            pa1,
            1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, cl1)))),
            k_excess,
            margin_cc,
            k_damped_z,
            margin_pa,
            max(-1.0, min(1.0, float(np1[0] - np1[2]))),
            0.0,
        ]
        feats.append(f96)
        pred_lbl = ep_d["cands"][c1_idx][0]
        is_hit = 1.0 if ((not ep_d["missing"]) and (pred_lbl == ep_d["gold_lbl"])) else 0.0
        ys.append(is_hit)
        doms.append(ep_d["dom"])
        miss_flags.append(bool(ep_d["missing"]))
        pair_apps.append(pa1)
        cos_ccs.append(float(ep_d["cos_cc"][c1_idx]))
        ms_q2cs.append(float(ep_d["ms_q2c"][c1_idx]))

    X = np.array(feats, dtype=np.float64)
    y = np.array(ys, dtype=np.float64)
    dom_arr = np.array(doms)
    miss_arr = np.array(miss_flags)
    pa_arr = np.array(pair_apps)
    cc_arr = np.array(cos_ccs)
    mq_arr = np.array(ms_q2cs)

    # Balanced per-domain weights + strong L2 regularization (excludes cos384 cone bias, preserves calibration)
    sw = np.ones(len(y), dtype=np.float64)
    for dname in ("banking", "clinc", "transfer", "bigk"):
        dmask = dom_arr == dname
        if np.any(dmask):
            sw[dmask] = min(2.4, 96.0 / float(np.sum(dmask)))
    sw[miss_arr] *= 1.35

    X_fit = X.copy()
    X_fit[:, 1] = 0.0  # Exclude uncentered cos384 cone bias cleanly BEFORE fitting b96
    w96, b96 = v96.fit_ridge_logistic(X_fit, y, reg=36.0, iters=900, sample_w=sw)
    w96[1] = 0.0
    w96[6] = max(0.0, float(w96[6]))
    w96[8] = max(0.25, float(w96[8]))
    w96[11] = -4.0
    pa_scalar = 1.0
    pb_scalar = 0.0
    probs_v96 = 1.0 / (1.0 + np.exp(-np.clip(X @ w96 + b96, -30.0, 30.0)))

    cos_floor_base = float(base_cal["choice_gate"]["min_cos_floor"])
    b_id_mask = (dom_arr == "banking") & (~miss_arr)
    b_ms_mask = (dom_arr == "banking") & miss_arr
    c_id_mask = (dom_arr == "clinc") & (~miss_arr)
    c_ms_mask = (dom_arr == "clinc") & miss_arr
    t_id_mask = (dom_arr == "transfer") & (~miss_arr)
    big_ms_mask = (dom_arr == "bigk") & miss_arr

    best_tuple = (0.78, 0.34, 0.10)
    best_obj = -1e9
    best_stats = {}
    for thr in np.linspace(0.74, 0.84, 11):
        for pa_fl in (0.26, 0.34, 0.42):
            for cc_fl in (0.08, 0.12, 0.16):
                acc_mask = (probs_v96 >= thr) & (pa_arr >= pa_fl) & ((cc_arr >= cc_fl) | (mq_arr >= cos_floor_base + 0.10))
                b_cr = float(np.sum(acc_mask & b_id_mask & (y > 0.5)) / max(1, int(np.sum(b_id_mask))))
                c_cr = float(np.sum(acc_mask & c_id_mask & (y > 0.5)) / max(1, int(np.sum(c_id_mask))))
                t_cr = float(np.sum(acc_mask & t_id_mask & (y > 0.5)) / max(1, int(np.sum(t_id_mask))))
                b_far = float(np.sum(acc_mask & b_ms_mask) / max(1, int(np.sum(b_ms_mask))))
                c_far = float(np.sum(acc_mask & c_ms_mask) / max(1, int(np.sum(c_ms_mask))))
                big_far = float(np.sum(acc_mask & big_ms_mask) / max(1, int(np.sum(big_ms_mask))))
                worst_far = max(b_far, c_far, big_far)
                macro_cr = 0.45 * b_cr + 0.45 * c_cr + 0.10 * t_cr
                penalty = 3.2 * max(0.0, worst_far - max_mfar_target)
                obj = macro_cr - penalty + 1e-4 * (0.08 - worst_far)
                if obj > best_obj:
                    best_obj = obj
                    best_tuple = (float(thr), float(pa_fl), float(cc_fl))
                    best_stats = {
                        "b_cr": round(b_cr, 4),
                        "c_cr": round(c_cr, 4),
                        "t_cr": round(t_cr, 4),
                        "b_far": round(b_far, 4),
                        "c_far": round(c_far, 4),
                        "big_far": round(big_far, 4),
                    }

    v96_gate = dict(base_cal["v96_gate"])
    v96_gate["accept_weights_v96"] = [float(x) for x in w96]
    v96_gate["accept_bias_v96"] = float(b96)
    v96_gate["platt_a_v96"] = pa_scalar
    v96_gate["platt_b_v96"] = pb_scalar
    v96_gate["accept_threshold_v96"] = best_tuple[0]
    v96_gate["min_pair_app_floor"] = best_tuple[1]
    v96_gate["min_cos_centered_floor"] = best_tuple[2]
    base_cal["v96_gate"] = v96_gate
    base_cal["cal_summary"]["v97_cal_pareto"] = {
        "max_mfar_target": max_mfar_target,
        "rank_weights": [round(float(x), 4) for x in best_wr],
        "thr": best_tuple[0],
        "pa_fl": best_tuple[1],
        "cc_fl": best_tuple[2],
        **best_stats,
    }
    return base_cal


def train_v97_single(
    cfg: v96.RunConfig,
    max_mfar_target: float,
    data_idx: v96.V96DataIndex,
    e5_subword_init: np.ndarray,
    tok,
    cal_bundle: dict,
    device: torch.device,
    use_bf16: bool,
    out_path: Path,
    e5_l12_pieces: np.ndarray | None,
) -> dict:
    random.seed(cfg.seed)
    np.random.seed(cfg.seed)
    torch.manual_seed(cfg.seed)
    if device.type == "cuda":
        torch.cuda.manual_seed_all(cfg.seed)
        torch.cuda.reset_peak_memory_stats(device)

    rng = np.random.default_rng(cfg.seed)
    net = v96.AlrV96Net(cfg, e5_subword_init).to(device)
    emb_params = [p for n, p in net.named_parameters() if n.startswith("emb.") or n == "pos_emb.weight"]
    other_params = [p for n, p in net.named_parameters() if not (n.startswith("emb.") or n == "pos_emb.weight")]
    stage2_steps = min(560, max(160, int(cfg.steps * 0.28)))
    stage1_steps = max(1, cfg.steps - stage2_steps)
    opt = torch.optim.AdamW([
        {"params": emb_params, "lr": cfg.lr * 1.25, "weight_decay": 1e-4},
        {"params": other_params, "lr": cfg.lr * 0.96, "weight_decay": 1e-3},
    ])
    warmup = min(80, max(20, stage1_steps // 10))
    sched = torch.optim.lr_scheduler.LambdaLR(
        opt,
        lambda st: (st + 1) / warmup if st < warmup else max(0.06, 0.5 * (1.0 + math.cos(math.pi * (st - warmup) / max(1, stage1_steps - warmup)))),
    )

    e5_l12_cent = None
    if e5_l12_pieces is not None and len(e5_l12_pieces) == cfg.vocab_size:
        l12_t = torch.from_numpy(e5_l12_pieces.astype(np.float32)).to(device)
        e5_l12_cent = F.normalize(l12_t - data_idx.e5_raw_mean, dim=-1, eps=1e-6)

    t0 = time.perf_counter()
    amp_dtype = torch.bfloat16 if (use_bf16 and device.type == "cuda") else torch.float32
    use_amp = use_bf16 and device.type == "cuda"
    nan_count = 0
    n_e5_rows = int(data_idx.e5.shape[0])
    n_orig = data_idx.n_orig
    last_losses = {}
    backbone_frozen = False

    net.train()
    for step in range(cfg.steps):
        if step == stage1_steps and not backbone_frozen:
            backbone_frozen = True
            for mod in (net.emb, net.pos_emb, net.ln0, net.conv, net.ln1, net.layers, net.attn_pool, net.sent_proj, net.tok_proj):
                for p in mod.parameters():
                    p.requires_grad_(False)
            net.emb_scale.requires_grad_(False)
            net.cls_mix.requires_grad_(False)
            net.logit_temp.requires_grad_(False)
            tr_params = [p for p in net.parameters() if p.requires_grad]
            opt = torch.optim.AdamW(tr_params, lr=cfg.lr * 0.85, weight_decay=2e-3)
            sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=stage2_steps, eta_min=cfg.lr * 0.08)

        opt.zero_grad(set_to_none=True)
        chunks_ids: list[torch.Tensor] = []
        chunks_lc: list[torch.Tensor] = []
        slices: dict[str, tuple[int, int]] = {}
        cur = 0

        def push_idx(name: str, arr_cpu: torch.Tensor) -> None:
            nonlocal cur
            n = int(arr_cpu.shape[0])
            slices[name] = (cur, cur + n)
            chunks_ids.append(data_idx.ids[arr_cpu.to(device)])
            chunks_lc.append(data_idx.lens_cpu[arr_cpu])
            cur += n

        e5_b_cpu = None
        wp_sel_cpu = None
        run_heads = backbone_frozen
        if not backbone_frozen:
            if n_e5_rows > n_orig:
                e5_orig_p = rng.integers(0, n_orig, size=168)
                e5_ext_p = rng.integers(n_orig, n_e5_rows, size=24)
                e5_b_np = np.concatenate([e5_orig_p, e5_ext_p])
            else:
                e5_b_np = rng.integers(0, n_orig, size=192)
            e5_b_cpu = torch.from_numpy(e5_b_np.astype(np.int64))
            push_idx("e5", e5_b_cpu)
            if e5_l12_cent is not None and len(data_idx.word_piece_idx) > 0:
                wp_sel_np = data_idx.word_piece_idx[rng.integers(0, len(data_idx.word_piece_idx), size=144)]
                wp_sel_cpu = torch.from_numpy(wp_sel_np)
                n_wp = int(wp_sel_cpu.shape[0])
                slices["wp"] = (cur, cur + n_wp)
                chunks_ids.append(data_idx.piece_ids[wp_sel_cpu.to(device)])
                chunks_lc.append(data_idx.piece_lens_cpu[wp_sel_cpu])
                cur += n_wp

        # Choice batch (32 queries per step preserving E5/Noul capacity ratio cleanly)
        use_meta = len(data_idx.meta_q_arr) > 0 and ((step % 2 == 0) if backbone_frozen else (step % 3 == 2))
        div_a_np = None
        div_b_np = None
        if use_meta:
            mp = rng.integers(0, len(data_idx.meta_q_arr), size=32)
            q_b_cpu = torch.from_numpy(data_idx.meta_q_arr[mp])
            g_raw = data_idx.meta_g_arr[mp]
            uniq_m: list[int] = []
            seen_m: set[int] = set()
            g_map: dict[int, int] = {}
            for mg in g_raw:
                mgi = int(mg)
                if mgi not in seen_m:
                    seen_m.add(mgi)
                    g_map[mgi] = len(uniq_m)
                    uniq_m.append(mgi)
            for di in rng.permutation(len(data_idx.meta_prim_np)):
                dii = int(di)
                if dii not in seen_m:
                    seen_m.add(dii)
                    uniq_m.append(dii)
                    if len(uniq_m) >= 96:
                        break
            push_idx("cq", q_b_cpu)
            cg_idx = torch.tensor([g_map[int(mg)] for mg in g_raw], dtype=torch.long, device=device)
            src_m = data_idx.meta_para_np if (step % 4 == 2) else data_idx.meta_prim_np
            c_cpu = torch.from_numpy(src_m[np.array(uniq_m, dtype=np.int64)])
            push_idx("cand", c_cpu)
        else:
            p_sel = data_idx.pools[int(rng.choice(len(data_idx.pools), p=data_idx.pool_probs))]
            q_pick = rng.integers(0, len(p_sel["q_idx"]), size=32)
            q_b_cpu = torch.from_numpy(p_sel["q_idx"][q_pick])
            push_idx("cq", q_b_cpu)
            cg_idx = torch.from_numpy(p_sel["g_idx"][q_pick]).to(device)
            c_cpu = p_sel["para_idx_cpu"] if (step % 3 == 1) else p_sel["prim_idx_cpu"]
            push_idx("cand", c_cpu)

        if not backbone_frozen:
            bp_pick = rng.integers(0, len(data_idx.bi_a), size=48)
            push_idx("ba", torch.from_numpy(data_idx.bi_a[bp_pick]))
            push_idx("bb", torch.from_numpy(data_idx.bi_b[bp_pick]))
        elif len(data_idx.diverse_idx) >= 24:
            div_a_np = data_idx.diverse_idx[rng.integers(0, len(data_idx.diverse_idx), size=24)]
            div_b_np = data_idx.diverse_idx[rng.integers(0, len(data_idx.diverse_idx), size=24)]
            push_idx("da", torch.from_numpy(div_a_np))
            push_idx("db", torch.from_numpy(div_b_np))

        if run_heads:
            # Balanced 32 pos (including live ID gold pairs) : 32 neg (hard structural + ood + cross-pool missing)
            pa_pos_h = rng.integers(0, len(data_idx.pa_pos_hi), size=10)
            pa_pos_s = rng.integers(0, len(data_idx.pa_pos), size=10)
            live_pos = np.stack([q_b_cpu[:12].numpy(), c_cpu[cg_idx[:12].cpu()].numpy()], axis=1)
            pa_hard_p = rng.integers(0, len(data_idx.pa_neg_hard), size=14)
            pa_ood_p = rng.integers(0, len(data_idx.pa_neg_ood), size=10)
            miss_q_list, miss_c_list = [], []
            for _m in range(8):
                p_a = data_idx.pools[int(rng.choice(len(data_idx.pools), p=data_idx.pool_probs))]
                p_b = data_idx.pools[int(rng.integers(0, len(data_idx.pools)))]
                if p_a["name"] == p_b["name"] and len(data_idx.pools) > 1:
                    p_b = data_idx.pools[(data_idx.pools.index(p_b) + 1) % len(data_idx.pools)]
                qa_i = int(p_a["q_idx"][int(rng.integers(0, len(p_a["q_idx"])))])
                cb_arr = p_b["prim_idx_cpu"].numpy()
                cb_i = int(cb_arr[int(rng.integers(0, len(cb_arr)))])
                miss_q_list.append(qa_i)
                miss_c_list.append(cb_i)
            live_miss = np.stack([np.array(miss_q_list, dtype=np.int64), np.array(miss_c_list, dtype=np.int64)], axis=1)
            pa_static = np.concatenate(
                [data_idx.pa_pos_hi[pa_pos_h], data_idx.pa_pos[pa_pos_s], live_pos, data_idx.pa_neg_hard[pa_hard_p], data_idx.pa_neg_ood[pa_ood_p], live_miss],
                axis=0,
            )
            push_idx("paq", torch.from_numpy(pa_static[:, 0]))
            push_idx("pac", torch.from_numpy(pa_static[:, 1]))

        if cfg.enable_noul and run_heads:
            n_q_parts, n_p_parts, n_t_parts = [], [], []
            for cls_i in range(3):
                for b_arr in (data_idx.noul_hi_buckets[cls_i], data_idx.noul_en_buckets[cls_i], data_idx.noul_pt_buckets[cls_i]):
                    bsi, bpi, bsoft = b_arr
                    pk = rng.integers(0, len(bsi), size=10)
                    n_q_parts.append(bsi[pk])
                    n_p_parts.append(bpi[pk])
                    n_t_parts.append(bsoft[pk])
            push_idx("nq", torch.from_numpy(np.concatenate(n_q_parts)))
            push_idx("np", torch.from_numpy(np.concatenate(n_p_parts)))
            n_targets = torch.from_numpy(np.concatenate(n_t_parts, axis=0)).to(device)

        if cfg.enable_score and run_heads:
            sts_pick = rng.integers(0, len(data_idx.sts_a), size=20)
            push_idx("sa", torch.from_numpy(data_idx.sts_a[sts_pick]))
            push_idx("sb", torch.from_numpy(data_idx.sts_b[sts_pick]))
            sy_tgt = data_idx.sts_y[sts_pick]
            sg_pick = rng.integers(0, len(data_idx.score_groups), size=8)
            sq_idxs, sl_idxs, sc_gold, sc_norms, g_sizes = [], [], [], [], []
            for gi in sg_pick:
                qi, lv_arr, gl, gn = data_idx.score_groups[int(gi)]
                sq_idxs.append(qi)
                sl_idxs.append(lv_arr)
                sc_gold.append(gl)
                sc_norms.append(gn)
                g_sizes.append(len(lv_arr))
            all_sq_cpu = torch.cat([torch.full((g_sizes[k],), sq_idxs[k], dtype=torch.long) for k in range(len(sg_pick))])
            all_sl_cpu = torch.cat([torch.from_numpy(sl_idxs[k]) for k in range(len(sg_pick))])
            push_idx("gq", all_sq_cpu)
            push_idx("gl", all_sl_cpu)

        cat_ids = torch.cat(chunks_ids, dim=0)
        cat_lens_cpu = torch.cat(chunks_lc, dim=0)
        if int(cat_ids.max().item()) >= cfg.vocab_size or int(cat_ids.min().item()) < 0:
            raise RuntimeError(f"step={step} cat_ids out of range [0,{cfg.vocab_size}): min={cat_ids.min().item()} max={cat_ids.max().item()}")
        if int(cat_lens_cpu.min().item()) <= 0 or int(cat_lens_cpu.max().item()) > MAX_SEQ_LEN:
            raise RuntimeError(f"step={step} cat_lens out of range: min={cat_lens_cpu.min().item()} max={cat_lens_cpu.max().item()}")
        if not backbone_frozen and "e5" in slices:
            e0, e1 = slices["e5"]
            ar = torch.arange(MAX_SEQ_LEN, device=device).unsqueeze(0)
            dmk = (torch.rand(e1 - e0, MAX_SEQ_LEN, device=device) < 0.06) & (ar > 0) & (ar < (cat_lens_cpu[e0:e1].to(device).unsqueeze(1) - 1))
            cat_ids = cat_ids.clone()
            cat_ids[e0:e1] = cat_ids[e0:e1].masked_fill(dmk, 3)

        with torch.autocast(device_type=device.type, dtype=amp_dtype, enabled=use_amp):
            all_sv, all_tv, all_xv, all_mk, all_nxv = net.encode_batch(
                cat_ids, cat_lens_cpu.to(device), lens_cpu=cat_lens_cpu, include_noul_xa=True
            )

            def take(name: str):
                s0, s1 = slices[name]
                return all_sv[s0:s1], all_tv[s0:s1], all_xv[s0:s1], all_mk[s0:s1]

            def take_noul(name: str):
                s0, s1 = slices[name]
                return all_sv[s0:s1], all_tv[s0:s1], all_nxv[s0:s1], all_mk[s0:s1]

            loss = net.head_choice.bias * 0.0
            l_e5_cos = torch.tensor(0.0, device=device)
            if not backbone_frozen and e5_b_cpu is not None:
                e5_b_gpu = e5_b_cpu.to(device)
                sv_e5, _, _, _ = take("e5")
                t_e5 = data_idx.e5[e5_b_gpu]
                t_e5_c = data_idx.e5_cent_norm[e5_b_gpu]
                l_e5_cos = (1.0 - (sv_e5 * t_e5).sum(dim=-1)).mean()
                sv_c_n = F.normalize(sv_e5 - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                l_cent_cos = (1.0 - (sv_c_n * t_e5_c).sum(dim=-1)).mean()
                s_sim = (sv_c_n @ sv_c_n.t()) / 0.04
                t_sim = (t_e5_c @ t_e5_c.t()) / 0.04
                l_e5_rel = F.kl_div(F.log_softmax(s_sim, dim=-1), F.softmax(t_sim, dim=-1), reduction="batchmean")
                cr_logits = (sv_c_n @ t_e5_c.t()) * 24.0
                tgt = torch.arange(sv_e5.shape[0], device=device)
                l_e5_cr = 0.5 * (F.cross_entropy(cr_logits, tgt) + F.cross_entropy(cr_logits.t(), tgt))
                l_anc = ((net.emb.weight - net.emb_anchor) ** 2).mean()
                loss = loss + cfg.w_e5_cos * l_e5_cos + cfg.w_e5_cent * l_cent_cos + cfg.w_e5_rel * l_e5_rel + cfg.w_e5_cr * l_e5_cr + cfg.w_emb_anchor * l_anc

                if wp_sel_cpu is not None and e5_l12_cent is not None:
                    sv_wp, _, _, _ = take("wp")
                    sv_wp_c = F.normalize(sv_wp - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                    tw_wp_c = e5_l12_cent[wp_sel_cpu.to(device)]
                    wp_logits = (sv_wp_c @ tw_wp_c.t()) * 22.0
                    wp_tgt = torch.arange(len(wp_sel_cpu), device=device)
                    l_wp = 0.65 * (1.0 - (sv_wp_c * tw_wp_c).sum(dim=-1)).mean() + 0.35 * 0.5 * (F.cross_entropy(wp_logits, wp_tgt) + F.cross_entropy(wp_logits.t(), wp_tgt))
                    loss = loss + cfg.w_wordpiece * l_wp

            # Choice & live hard-sibling pair_app
            q_sv, q_tv, q_xv, q_mk = take("cq")
            c_sv, c_tv, c_xv, c_mk = take("cand")
            q_sv_c = F.normalize(q_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
            c_sv_c = F.normalize(c_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)

            k_hard_n = min(15, c_sv.shape[0] - 1) if backbone_frozen else min(11, c_sv.shape[0] - 1)
            with torch.no_grad():
                neg_scores = (q_sv_c @ c_sv_c.t()).clone()
                neg_scores[torch.arange(len(cg_idx), device=device), cg_idx] = -99.0
                hard_cols = torch.topk(neg_scores, k=k_hard_n, dim=-1).indices
                cand_sub = torch.cat([cg_idx.unsqueeze(1), hard_cols], dim=1)
                if int(cand_sub.max().item()) >= int(c_sv.shape[0]) or int(cand_sub.min().item()) < 0:
                    raise RuntimeError(f"step={step} cand_sub out of range: c_sv={c_sv.shape[0]} min={cand_sub.min().item()} max={cand_sub.max().item()}")

            b_c, kh = cand_sub.shape
            sub_q_tv = q_tv.unsqueeze(1).expand(-1, kh, -1, -1).reshape(b_c * kh, MAX_SEQ_LEN, -1)
            sub_q_mk = q_mk.unsqueeze(1).expand(-1, kh, -1).reshape(b_c * kh, MAX_SEQ_LEN)
            sub_c_tv = c_tv[cand_sub.reshape(-1)]
            sub_c_mk = c_mk[cand_sub.reshape(-1)]
            mq2c, mc2q = v96.maxsim_matrix(sub_q_tv, sub_q_mk, sub_c_tv, sub_c_mk)
            ms_logits = ((mq2c + mc2q) * 0.5).view(b_c, kh) * 15.0
            l_ce_ms = F.cross_entropy(ms_logits, torch.zeros(b_c, dtype=torch.long, device=device))

            if not backbone_frozen:
                temp = net.logit_temp.exp().clamp(5.0, 45.0)
                logits_cos = (q_sv_c @ c_sv_c.t()) * temp
                l_ce_cos = F.cross_entropy(logits_cos, cg_idx, label_smoothing=0.02)
                ba_sv, _, _, _ = take("ba")
                bb_sv, _, _, _ = take("bb")
                ba_sv_c = F.normalize(ba_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                bb_sv_c = F.normalize(bb_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                bi_mat = (ba_sv_c @ bb_sv_c.t()) * 20.0
                bi_t = torch.arange(ba_sv.shape[0], device=device)
                l_bi = 0.5 * (F.cross_entropy(bi_mat, bi_t) + F.cross_entropy(bi_mat.t(), bi_t))
                l_choice_v = 1.05 * l_ce_cos + 0.50 * l_ce_ms + 0.90 * l_bi
            else:
                sub_q_xv = q_xv.unsqueeze(1).expand(-1, kh, -1, -1).reshape(b_c * kh, MAX_SEQ_LEN, -1)
                sub_c_xv = c_xv[cand_sub.reshape(-1)]
                ch_log, _, _, _ = net.cross_attend_batch(sub_q_xv, sub_q_mk, sub_c_xv, sub_c_mk, hc_drop=0.10, use_noul_branch=False)
                ch_mat = ch_log.view(b_c, kh)
                l_ce_cross = F.cross_entropy(ch_mat, torch.zeros(b_c, dtype=torch.long, device=device))
                with torch.no_grad():
                    e5_sub = (data_idx.e5_cent_norm[q_b_cpu.to(device)].unsqueeze(1) * data_idx.e5_cent_norm[c_cpu.to(device)][cand_sub]).sum(dim=-1)
                l_esim_e5_hard = F.kl_div(F.log_softmax(ch_mat, dim=-1), F.softmax(e5_sub / 0.04, dim=-1), reduction="batchmean")
                l_choice_v = 0.65 * l_ce_cross + 0.85 * l_esim_e5_hard
                if div_a_np is not None and div_b_np is not None:
                    _, _, da_xv, da_mk = take("da")
                    _, _, db_xv, db_mk = take("db")
                    e5_a = data_idx.e5_cent_norm[torch.from_numpy(div_a_np).to(device)]
                    e5_b = data_idx.e5_cent_norm[torch.from_numpy(div_b_np).to(device)]
                    tgt_sim = e5_a @ e5_b.t()
                    cols = rng.integers(0, 24, size=(24, 4))
                    ri = torch.arange(24, device=device).unsqueeze(1).expand(-1, 4).reshape(-1)
                    ci = torch.from_numpy(cols.reshape(-1)).to(device=device, dtype=torch.long)
                    t_tgt = tgt_sim[ri, ci]
                    ch_p, _, _, _ = net.cross_attend_batch(da_xv[ri], da_mk[ri], db_xv[ci], db_mk[ci], hc_drop=0.10, use_noul_branch=False)
                    l_esim_e5 = F.kl_div(F.log_softmax(ch_p.view(24, 4), dim=-1), F.softmax(t_tgt.view(24, 4) * 8.0, dim=-1), reduction="batchmean")
                    l_choice_v = l_choice_v + 0.45 * l_esim_e5
            loss = loss + cfg.w_choice * l_choice_v

            l_pa_v = torch.tensor(0.0, device=device)
            if run_heads:
                drop_st = 0.10 if backbone_frozen else 0.06
                _, _, pax_q, pam_q = take("paq")
                _, _, pax_c, pam_c = take("pac")
                _, pa_static_log, _, _ = net.cross_attend_batch(pax_q, pam_q, pax_c, pam_c, hc_drop=drop_st, use_noul_branch=False, detach_pair_app=False)
                # Static slices: 32 pos (10 hi + 10 std + 12 live_pos), 32 neg (14 hard + 10 ood + 8 live_miss)
                pa_static_tgt = torch.tensor([0.96] * 32 + [0.02] * 32, dtype=torch.float32, device=device)
                l_pa_static = F.binary_cross_entropy_with_logits(pa_static_log, pa_static_tgt)

                # Mild detached same-pool hard-sibling BCE without margin explosion (preserves smooth p_app!)
                sib_k = min(4, k_hard_n)
                if sib_k > 0:
                    sib_pick = torch.randint(0, sib_k, (8,), device=device)
                    sib_c_idx = hard_cols[:8].gather(1, sib_pick.unsqueeze(1)).squeeze(1)
                    _, pa_live_sib, _, _ = net.cross_attend_batch(
                        q_xv[:8], q_mk[:8], c_xv[sib_c_idx], c_mk[sib_c_idx], hc_drop=drop_st, use_noul_branch=False, detach_pair_app=True
                    )
                    l_pa_sib = F.binary_cross_entropy_with_logits(pa_live_sib, torch.full((8,), 0.08, device=device))
                    l_pa_v = 0.85 * l_pa_static + 0.15 * l_pa_sib
                else:
                    l_pa_v = l_pa_static
                loss = loss + cfg.w_pair_app * l_pa_v

            l_noul_v = torch.tensor(0.0, device=device)
            if cfg.enable_noul and run_heads:
                _, _, nx_s, nm_s = take_noul("nq")
                _, _, nx_p, nm_p = take_noul("np")
                _, _, nli_logits, _ = net.cross_attend_batch(nx_s, nm_s, nx_p, nm_p, hc_drop=0.12, use_noul_branch=True)
                l_noul_v = F.kl_div(F.log_softmax(nli_logits, dim=-1), n_targets, reduction="batchmean")
                loss = loss + cfg.w_noul * l_noul_v

            l_score_v = torch.tensor(0.0, device=device)
            if cfg.enable_score and run_heads:
                sa_sv, _, sa_xv, sa_mk = take_noul("sa")
                sb_sv, _, sb_xv, sb_mk = take_noul("sb")
                _, _, _, st_log = net.cross_attend_batch(sa_xv, sa_mk, sb_xv, sb_mk, hc_drop=0.08, use_noul_branch=True)
                s_cos = ((sa_sv * sb_sv).sum(dim=-1) + 0.1).clamp(0.0, 1.0)
                st_sig = torch.sigmoid(st_log)
                l_sts = F.smooth_l1_loss(0.65 * st_sig + 0.35 * s_cos, sy_tgt)
                st_diff_t = sy_tgt.unsqueeze(1) - sy_tgt.unsqueeze(0)
                st_diff_p = st_sig.unsqueeze(1) - st_sig.unsqueeze(0)
                pair_m = st_diff_t > 0.25
                l_sts_rank = F.relu(0.15 - st_diff_p)[pair_m].mean() if torch.any(pair_m) else torch.tensor(0.0, device=device)

                gq_sv, gq_tv, gq_xv, gq_mk = take_noul("gq")
                gl_sv, gl_tv, gl_xv, gl_mk = take_noul("gl")
                mq2l, ml2q = v96.maxsim_matrix(gq_tv, gq_mk, gl_tv, gl_mk)
                _, _, g_nli, g_slog = net.cross_attend_batch(gq_xv, gq_mk, gl_xv, gl_mk, hc_drop=0.08, use_noul_branch=True)
                g_pn = torch.softmax(g_nli, dim=-1)
                comb_s = (
                    2.4 * (gq_sv * gl_sv).sum(dim=-1)
                    + 1.3 * mq2l
                    + 0.9 * ml2q
                    + 1.4 * g_slog
                    + 0.7 * (g_pn[:, 0] - g_pn[:, 2])
                ) / 0.42
                l_rub = torch.tensor(0.0, device=device)
                off = 0
                for k, sz in enumerate(g_sizes):
                    sl_logits = comb_s[off : off + sz]
                    l_rub = l_rub + F.cross_entropy(sl_logits.unsqueeze(0), torch.tensor([sc_gold[k]], device=device))
                    pr = torch.softmax(sl_logits, dim=0)
                    pos = torch.linspace(0.0, 1.0, sz, device=device, dtype=pr.dtype)
                    l_rub = l_rub + 1.2 * F.smooth_l1_loss((pr * pos).sum(), torch.tensor(sc_norms[k], device=device, dtype=pr.dtype))
                    off += sz
                l_rub = l_rub / len(g_sizes)
                l_score_v = l_sts + 0.35 * l_sts_rank + 1.15 * l_rub
                s_scale = cfg.w_score if backbone_frozen else 0.55 * cfg.w_score
                loss = loss + s_scale * l_score_v

        if not torch.isfinite(loss):
            nan_count += 1
            opt.zero_grad(set_to_none=True)
            continue

        loss.backward()
        torch.nn.utils.clip_grad_norm_([p for p in net.parameters() if p.requires_grad], 1.0)
        opt.step()
        sched.step()
        if step == cfg.steps - 1 or (step + 1) % 350 == 0 or (step + 1 == stage1_steps):
            last_losses = {
                "step": step + 1,
                "total": float(loss.item()),
                "e5_cos": float(l_e5_cos.item()),
                "choice": float(l_choice_v.item()),
                "pair_app": float(l_pa_v.item()),
                "noul": float(l_noul_v.item()),
                "score": float(l_score_v.item()),
            }
            print(
                f"  [{cfg.name}] step={step+1}/{cfg.steps} loss={last_losses['total']:.3f} e5={last_losses['e5_cos']:.3f} "
                f"ch={last_losses['choice']:.3f} pa={last_losses['pair_app']:.3f} nl={last_losses['noul']:.3f} sc={last_losses['score']:.3f}",
                flush=True,
            )

    train_s = time.perf_counter() - t0
    peak_vram_mib = (torch.cuda.max_memory_allocated(device) / (1024 * 1024)) if device.type == "cuda" else 0.0

    qnet = v96.AlrV96Net(cfg, e5_subword_init).to(device)
    v96.apply_quantized_weights_copy(net, qnet)
    out_path = out_path.resolve()
    cal_res = calibrate_v97_choice_and_noul(qnet, tok, cfg, data_idx.texts, cal_bundle, device, max_mfar_target)
    file_bytes, cal_summary = v96.export_model_alrsr1(qnet, tok, cfg, cal_res, out_path, train_pairs=len(data_idx.texts))
    print(
        f"  -> Exported {out_path.name} ({file_bytes / (1024*1024):.2f} MiB) in {train_s:.1f}s | "
        f"peak_vram={peak_vram_mib:.1f} MiB | cal={cal_summary}",
        flush=True,
    )
    res_obj = {
        "name": cfg.name,
        "config": asdict(cfg),
        "max_mfar_target": max_mfar_target,
        "artifact_path": str(out_path.relative_to(ROOT)).replace("\\", "/"),
        "artifact_bytes": file_bytes,
        "artifact_mib": round(file_bytes / (1024 * 1024), 3),
        "train_seconds": round(train_s, 2),
        "steps_per_sec": round(cfg.steps / max(1e-6, train_s), 2),
        "peak_vram_mib": round(peak_vram_mib, 2),
        "nan_steps": nan_count,
        "final_losses": last_losses,
        "cal_summary": cal_summary,
    }
    del net, qnet
    if device.type == "cuda":
        torch.cuda.empty_cache()
    return res_obj


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["pareto", "seeds", "all"], default="pareto")
    parser.add_argument("--only", type=str, default="", help="Comma-separated run names to execute")
    parser.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    parser.add_argument("--precision", choices=["bf16", "fp32"], default="bf16")
    args = parser.parse_args()

    device = torch.device("cuda" if (args.device == "auto" and torch.cuda.is_available()) else ("cpu" if args.device == "auto" else args.device))
    use_bf16 = args.precision == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()
    phys_cores = max(2, (os.cpu_count() or 8) // 2)
    torch.set_num_threads(min(8, phys_cores))
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True
        torch.backends.cudnn.benchmark = True

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    print(
        f"ALR V9.7 Trainer | device={device} ({torch.cuda.get_device_name(device) if device.type=='cuda' else 'CPU'}) | bf16={use_bf16}",
        flush=True,
    )
    v2_bundle = CACHE_DIR / "v9_6_train_bundle_v2.json"
    v2_embs = CACHE_DIR / "v9_6_train_e5_embs_v2.npy"
    train_bundle = json.loads((v2_bundle if v2_bundle.exists() else (CACHE_DIR / "v9_6_train_bundle.json")).read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE_DIR / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(v2_embs if v2_embs.exists() else (CACHE_DIR / "v9_6_train_e5_embs.npy"))
    sub_npz = np.load(CACHE_DIR / "v9_5_e5_subword_init.npz")
    l12_path = CACHE_DIR / "v9_6_e5_l12_pieces_24576.npy"
    e5_l12_24k = np.load(l12_path) if l12_path.exists() else None
    all_texts = [k for k, _ in sorted(train_bundle["text_to_idx"].items(), key=lambda kv: kv[1])]

    configs: list[tuple[v96.RunConfig, float]] = []
    if args.mode in ("pareto", "all"):
        configs.extend([
            (v96.RunConfig(name="v97_pareto_p5m_seed11", vocab_size=16384, dim=128, num_layers=1, hidden_dir=48, ff_dim=256, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=64, steps=1400, seed=11, two_stage=True, use_v96_ext=True, balance_clinc=True, w_e5_rel=3.2, w_emb_anchor=0.02, w_pair_app=0.55, w_noul=2.25, w_score=1.40), 0.055),
            (v96.RunConfig(name="v97_pareto_p8m_seed11", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=1600, seed=11, two_stage=True, use_v96_ext=True, balance_clinc=True, w_e5_rel=3.2, w_emb_anchor=0.02, w_pair_app=0.55, w_noul=2.25, w_score=1.40), 0.065),
            (v96.RunConfig(name="v97_primary_seed11", vocab_size=24576, dim=256, num_layers=2, hidden_dir=96, ff_dim=512, tok_dim=64, cross_dim=64, esim_hidden=96, cross_hidden=128, steps=2000, seed=11, two_stage=True, use_v96_ext=True, balance_clinc=True, w_e5_rel=3.2, w_emb_anchor=0.02, w_pair_app=0.55, w_noul=2.25, w_score=1.40), 0.065),
        ])
    if args.mode in ("seeds", "all"):
        for sd in (23, 37, 51, 71):
            configs.append((v96.RunConfig(name=f"v97_primary_seed{sd}", vocab_size=24576, dim=256, num_layers=2, hidden_dir=96, ff_dim=512, tok_dim=64, cross_dim=64, esim_hidden=96, cross_hidden=128, steps=2000, seed=sd, two_stage=True, use_v96_ext=True, balance_clinc=True, w_e5_rel=3.2, w_emb_anchor=0.02, w_pair_app=0.55, w_noul=2.25, w_score=1.40), 0.065))

    if args.only:
        want = {x.strip() for x in args.only.split(",") if x.strip()}
        configs = [(c, m) for c, m in configs if c.name in want]

    summary_path = AUDIT_DIR / f"v9.7-train-runs-{args.mode}.json"
    existing_by_name = {}
    if summary_path.exists():
        try:
            existing_obj = json.loads(summary_path.read_text(encoding="utf-8"))
            for r in existing_obj.get("runs", []):
                existing_by_name[r["name"]] = r
        except Exception:
            pass

    cache_by_v: dict[int, tuple] = {}
    pretok_meta = {}
    results = []
    for cfg, max_mfar in configs:
        if cfg.vocab_size not in cache_by_v:
            sp_path = CACHE_DIR / f"v9_5_sp_vocab_{cfg.vocab_size}.json"
            tok_raw = v96.UnigramViterbiFast(sp_path)
            tok_warm, pretok_hit, pretok_ms = build_warm_tokenizer(tok_raw, all_texts)
            print(f"[vocab={cfg.vocab_size}] Pre-tokenization cache: hit={pretok_hit} load_ms={pretok_ms} texts={len(all_texts)}", flush=True)
            didx = v96.V96DataIndex(train_bundle, e5_embs, tok_warm, device)
            enhance_v97_data_index(didx, train_bundle, tok_warm, device)
            e5_init = sub_npz[f"emb_{cfg.vocab_size}"].astype(np.float32)
            cache_by_v[cfg.vocab_size] = (didx, tok_warm, e5_init)
            pretok_meta[str(cfg.vocab_size)] = {"cache_hit": pretok_hit, "load_ms": pretok_ms}
        didx, tok_warm, e5_init = cache_by_v[cfg.vocab_size]
        out_path = OUT_DIR / f"{cfg.name}.alrsr1"
        res = train_v97_single(
            cfg, max_mfar, didx, e5_init, tok_warm, cal_bundle, device, use_bf16, out_path, e5_l12_24k
        )
        existing_by_name[cfg.name] = res
        results.append(res)
        if device.type == "cuda":
            torch.cuda.synchronize(device)

    merged_runs = list(existing_by_name.values())
    summary_path.write_text(
        json.dumps(
            {
                "mode": args.mode,
                "device": torch.cuda.get_device_name(device) if device.type == "cuda" else "CPU",
                "bf16": use_bf16,
                "pretok_cache": pretok_meta,
                "runs": merged_runs,
            },
            indent=2,
        ),
        encoding="utf-8",
    )
    print(f"Saved training summary -> {summary_path.relative_to(ROOT)}", flush=True)


if __name__ == "__main__":
    main()
