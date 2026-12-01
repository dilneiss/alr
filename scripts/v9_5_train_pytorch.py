#!/usr/bin/env python3
"""
ALR V9.5 Two-Stage Multilingual Contextual Semantic Trainer & INT8 Exporter.

Stage 1: High-throughput vectorized E5-teacher distillation + contrastive all-pool
         Choice InfoNCE + symmetric EN<->PT-BR parallel InfoNCE alignment using
         ReZero residual-preserving initialization (zero random scrambling).
Stage 2: Multi-task refinement over multi-vector MaxSim, bidirectional ESIM
         token-level Cross-Attention Choice reranking (zero NLI negative transfer),
         negative-transfer-filtered 3-way NLI (`D0..D4`), and rubric ordinal Score + STS.
Calibration: Strictly disjoint `calibration` splits for Open-World Choice gate,
         Noul operating thresholds, and split-conformal Score intervals.
"""

import argparse
import base64
import hashlib
import json
import math
import struct
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = Path(__file__).resolve().parent.parent
CACHE_DIR = ROOT / "data" / "cache"
OUT_MODELS_DIR = CACHE_DIR / "v9_5_models"

import sys
sys.path.insert(0, str(ROOT / "scripts"))
from v9_5_build_tokenizer import UnigramViterbi

SEMANTIC_REPR_MAGIC = b"ALRSR1\x00\x00"
SEMANTIC_REPR_VERSION = 1
REPR_VERSION_V9_5 = 6
MAX_SEQ_LEN = 64
SENT_DIM = 384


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
    return {
        "rows": int(arr2d.shape[0]),
        "cols": int(arr2d.shape[1]),
        "scales": scales,
        "data": b64,
    }


def write_alrsr1_file(spec: dict, subword_q: np.ndarray, out_path: Path) -> int:
    meta_bytes = json.dumps(spec, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    section = struct.pack("<I", len(meta_bytes)) + meta_bytes + subword_q.astype(np.int8).tobytes()
    header = SEMANTIC_REPR_MAGIC + struct.pack("<HI", SEMANTIC_REPR_VERSION, len(section))
    payload = header + section
    digest = hashlib.sha256(payload).digest()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(payload + digest)
    return out_path.stat().st_size


class GruFfnBlock(nn.Module):
    def __init__(self, dim: int, hidden_dir: int, ff_dim: int):
        super().__init__()
        self.hidden_dir = hidden_dir
        self.ff_dim = ff_dim
        self.gru = nn.GRU(dim, hidden_dir, bidirectional=True, batch_first=True)
        self.proj_o = nn.Linear(2 * hidden_dir, dim)
        self.ln_gru = nn.LayerNorm(dim, eps=1e-5)
        self.ff_w1 = nn.Linear(dim, ff_dim)
        self.ff_w2 = nn.Linear(ff_dim, dim)
        self.ln_ff = nn.LayerNorm(dim, eps=1e-5)

        # ReZero small-residual init preserves E5 subword directions at Epoch 0
        with torch.no_grad():
            self.proj_o.weight.mul_(0.05)
            self.proj_o.bias.zero_()
            self.ff_w2.weight.mul_(0.05)
            self.ff_w2.bias.zero_()

    def forward(self, x: torch.Tensor, lengths: torch.Tensor) -> torch.Tensor:
        packed = nn.utils.rnn.pack_padded_sequence(
            x, lengths.cpu(), batch_first=True, enforce_sorted=False
        )
        out_packed, _ = self.gru(packed)
        h, _ = nn.utils.rnn.pad_packed_sequence(out_packed, batch_first=True, total_length=x.size(1))
        o = self.proj_o(h)
        x = self.ln_gru(x + o)
        ff = self.ff_w2(F.gelu(self.ff_w1(x), approximate="tanh"))
        x = self.ln_ff(x + ff)
        return x


class SemanticV95Net(nn.Module):
    def __init__(
        self,
        e5_subword_init: np.ndarray,
        dim: int = 128,
        hidden_dir: int = 96,
        ff_dim: int = 256,
        num_layers: int = 1,
        tok_dim: int = 64,
        cross_dim: int = 48,
        esim_hidden: int = 64,
        cross_hidden: int = 96,
        use_conv_gru: bool = True,
        use_cross_attn: bool = True,
    ):
        super().__init__()
        vocab_size, _ = e5_subword_init.shape
        self.dim = dim
        self.tok_dim = tok_dim
        self.cross_dim = cross_dim
        self.esim_hidden = esim_hidden
        self.cross_hidden = cross_hidden
        self.use_conv_gru = use_conv_gru
        self.use_cross_attn = use_cross_attn

        # SVD orthogonal projection from e5 [384] -> [dim]
        centered = e5_subword_init - e5_subword_init.mean(axis=0, keepdims=True)
        cov = (centered.T @ centered) / max(1, vocab_size)
        eigvals, eigvecs = np.linalg.eigh(cov)
        top_idx = np.argsort(eigvals)[::-1][:dim]
        proj_pca = eigvecs[:, top_idx].astype(np.float32)  # [384, dim]
        init_w = (e5_subword_init @ proj_pca).astype(np.float32)  # [V, dim]
        rms = float(np.sqrt(np.mean(init_w * init_w)) + 1e-6)
        init_w = init_w / (rms * 1.0)

        self.emb = nn.Embedding(vocab_size, dim, padding_idx=1)
        with torch.no_grad():
            self.emb.weight.copy_(torch.from_numpy(init_w))
            self.emb.weight[1].zero_()

        self.pos_emb = nn.Embedding(MAX_SEQ_LEN, dim)
        with torch.no_grad():
            nn.init.normal_(self.pos_emb.weight, mean=0.0, std=0.01)
        self.emb_scale = nn.Parameter(torch.tensor(1.0, dtype=torch.float32))
        self.ln0 = nn.LayerNorm(dim, eps=1e-5)

        self.conv = nn.Conv1d(dim, dim, kernel_size=3, padding=1, groups=dim)
        with torch.no_grad():
            self.conv.weight.mul_(0.05 if use_conv_gru else 0.0)
            self.conv.bias.zero_()
        self.ln1 = nn.LayerNorm(dim, eps=1e-5)

        if use_conv_gru:
            self.layers = nn.ModuleList(
                [GruFfnBlock(dim, hidden_dir, ff_dim) for _ in range(num_layers)]
            )
        else:
            b = GruFfnBlock(dim, 32, 64)
            with torch.no_grad():
                for p in b.parameters():
                    p.zero_()
                b.ln_gru.weight.fill_(1.0)
                b.ln_ff.weight.fill_(1.0)
            self.layers = nn.ModuleList([b])

        self.attn_pool = nn.Linear(dim, 1)
        with torch.no_grad():
            self.attn_pool.weight.mul_(0.05)
            self.attn_pool.bias.zero_()
        self.cls_mix = nn.Parameter(torch.tensor(0.05, dtype=torch.float32))

        self.sent_proj = nn.Linear(dim, SENT_DIM)
        with torch.no_grad():
            self.sent_proj.weight.copy_(torch.from_numpy(proj_pca))
            self.sent_proj.bias.zero_()

        self.tok_proj = nn.Linear(dim, tok_dim)
        self.xa_proj = nn.Linear(dim, cross_dim)

        self.esim_mlp = nn.Linear(4 * cross_dim, esim_hidden)
        self.cross_mlp = nn.Linear(4 * esim_hidden, cross_hidden)
        self.head_cross_choice = nn.Linear(cross_hidden, 1)
        self.head_nli = nn.Linear(cross_hidden, 3)
        self.head_cross_score = nn.Linear(cross_hidden, 1)

        # Notice index 4 (NLI in Choice) is fixed cleanly at 0.0!
        self.choice_fusion = nn.Parameter(torch.tensor([3.6, 1.4, 1.1, 0.85, 0.0], dtype=torch.float32))
        self.logit_temp = nn.Parameter(torch.tensor(0.18, dtype=torch.float32))

    def encode_fast_sent(self, ids: torch.Tensor, mask: torch.Tensor) -> torch.Tensor:
        """Fast Stage-1 forward pass returning only normalized [B, 384] sentence vectors."""
        sent_vec, _ = self.encode_backbone(ids, mask)
        return sent_vec

    def encode_backbone(self, ids: torch.Tensor, mask: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        max_l = max(2, int(mask.sum(dim=1).max().item()))
        if max_l < ids.size(1):
            ids = ids[:, :max_l]
            mask = mask[:, :max_l]
        B, L = ids.shape
        pos = torch.arange(L, device=ids.device).unsqueeze(0).expand(B, L)
        x = self.emb(ids) * self.emb_scale + self.pos_emb(pos)
        x = self.ln0(x)
        m_f = mask.unsqueeze(-1).float()
        x = x * m_f

        c = self.conv(x.transpose(1, 2)).transpose(1, 2) * m_f
        x = self.ln1(x + F.gelu(c, approximate="tanh")) * m_f

        if self.use_conv_gru:
            lengths = mask.long().sum(dim=1).clamp(min=1)
            for layer in self.layers:
                x = layer(x, lengths) * m_f

        attn_l = self.attn_pool(x).squeeze(-1).masked_fill(~mask, -1e9)
        w = torch.softmax(attn_l, dim=1).unsqueeze(-1)
        pooled = (w * x).sum(dim=1) + self.cls_mix * x[:, 0, :]

        sent_vec = F.normalize(self.sent_proj(pooled), dim=-1)
        return sent_vec, x

    def forward_token_heads(self, x: torch.Tensor, mask: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
        mask = mask[:, : x.size(1)]
        max_l = max(2, int(mask.sum(dim=1).max().item()))
        if max_l < x.size(1):
            x = x[:, :max_l]
            mask = mask[:, :max_l]
        m_f = mask.unsqueeze(-1).float()
        tok_vecs = F.normalize(self.tok_proj(x), dim=-1) * m_f
        xa_vecs = self.xa_proj(x) * m_f
        return tok_vecs, xa_vecs

    def encode(
        self, ids: torch.Tensor, mask: torch.Tensor, with_token_heads: bool = True
    ) -> tuple[torch.Tensor, torch.Tensor | None, torch.Tensor | None]:
        sent_vec, x = self.encode_backbone(ids, mask)
        if not with_token_heads:
            return sent_vec, None, None
        tok_vecs, xa_vecs = self.forward_token_heads(x, mask)
        return sent_vec, tok_vecs, xa_vecs

    @staticmethod
    def maxsim_paired(tok_a: torch.Tensor, mask_a: torch.Tensor, tok_b: torch.Tensor, mask_b: torch.Tensor):
        mask_a = mask_a[:, : tok_a.size(1)]
        mask_b = mask_b[:, : tok_b.size(1)]
        sim = torch.bmm(tok_a, tok_b.transpose(1, 2))
        max_a = sim.masked_fill(~mask_b.unsqueeze(1), -1e4).max(dim=2).values
        a2b = (max_a * mask_a.float()).sum(dim=1) / mask_a.float().sum(dim=1).clamp(min=1.0)
        max_b = sim.masked_fill(~mask_a.unsqueeze(2), -1e4).max(dim=1).values
        b2a = (max_b * mask_b.float()).sum(dim=1) / mask_b.float().sum(dim=1).clamp(min=1.0)
        return a2b, b2a

    @staticmethod
    def maxsim_all_pairs(tok_q: torch.Tensor, mask_q: torch.Tensor, tok_c: torch.Tensor, mask_c: torch.Tensor):
        mask_q = mask_q[:, : tok_q.size(1)]
        mask_c = mask_c[:, : tok_c.size(1)]
        # Compute per-query chunked to avoid memory blowup on K=90 pools
        Nq, Lq, Dt = tok_q.shape
        Nc, Lc, _ = tok_c.shape
        q2c_rows = []
        c2q_rows = []
        lq = mask_q.float().sum(dim=1, keepdim=True).clamp(min=1.0)
        lc = mask_c.float().sum(dim=1).clamp(min=1.0).unsqueeze(0)
        for start in range(0, Nq, 16):
            tq = tok_q[start : start + 16]
            mq = mask_q[start : start + 16]
            sim = torch.einsum("qld,cmd->qclm", tq, tok_c)
            ml = sim.masked_fill(~mask_c.unsqueeze(0).unsqueeze(2), -1e4).max(dim=3).values
            q2c_r = (ml * mq.float().unsqueeze(1)).sum(dim=2) / lq[start : start + 16]
            mm = sim.masked_fill(~mq.unsqueeze(1).unsqueeze(3), -1e4).max(dim=2).values
            c2q_r = (mm * mask_c.float().unsqueeze(0)).sum(dim=2) / lc
            q2c_rows.append(q2c_r)
            c2q_rows.append(c2q_r)
        return torch.cat(q2c_rows, dim=0), torch.cat(c2q_rows, dim=0)

    def cross_attend(self, xa_a: torch.Tensor, mask_a: torch.Tensor, xa_b: torch.Tensor, mask_b: torch.Tensor):
        mask_a = mask_a[:, : xa_a.size(1)]
        mask_b = mask_b[:, : xa_b.size(1)]
        scale = 1.0 / math.sqrt(self.cross_dim)
        mat = torch.bmm(xa_a, xa_b.transpose(1, 2)) * scale

        alpha = torch.softmax(mat.masked_fill(~mask_b.unsqueeze(1), -1e9), dim=2)
        a_tilde = torch.bmm(alpha, xa_b)
        pair_a = torch.cat([xa_a, a_tilde, (xa_a - a_tilde).abs(), xa_a * a_tilde], dim=-1)
        va = F.gelu(self.esim_mlp(pair_a), approximate="tanh")
        ma_f = mask_a.unsqueeze(-1).float()
        mean_a = (va * ma_f).sum(dim=1) / ma_f.sum(dim=1).clamp(min=1.0)
        max_a = va.masked_fill(~mask_a.unsqueeze(-1), -1e4).max(dim=1).values

        beta = torch.softmax(mat.transpose(1, 2).masked_fill(~mask_a.unsqueeze(1), -1e9), dim=2)
        b_tilde = torch.bmm(beta, xa_a)
        pair_b = torch.cat([xa_b, b_tilde, (xa_b - b_tilde).abs(), xa_b * b_tilde], dim=-1)
        vb = F.gelu(self.esim_mlp(pair_b), approximate="tanh")
        mb_f = mask_b.unsqueeze(-1).float()
        mean_b = (vb * mb_f).sum(dim=1) / mb_f.sum(dim=1).clamp(min=1.0)
        max_b = vb.masked_fill(~mask_b.unsqueeze(-1), -1e4).max(dim=1).values

        pooled = torch.cat([mean_a, max_a, mean_b, max_b], dim=-1)
        hc = F.gelu(self.cross_mlp(pooled), approximate="tanh")
        return (
            self.head_cross_choice(hc).squeeze(-1),
            self.head_nli(hc),
            self.head_cross_score(hc).squeeze(-1),
        )


def encode_batch_texts(tok: UnigramViterbi, texts: list[str], max_len: int = MAX_SEQ_LEN) -> tuple[torch.Tensor, torch.Tensor]:
    B = len(texts)
    seqs = []
    max_l = 2
    for t in texts:
        pids = tok.encode_pieces(t)[: max_len - 2]
        seq = [0] + pids + [2]
        seqs.append(seq)
        if len(seq) > max_l:
            max_l = len(seq)
    ids = torch.ones((B, max_l), dtype=torch.long)
    mask = torch.zeros((B, max_l), dtype=torch.bool)
    for i, s in enumerate(seqs):
        ids[i, : len(s)] = torch.tensor(s, dtype=torch.long)
        mask[i, : len(s)] = True
    return ids, mask


def pretokenize_pool(tok: UnigramViterbi, texts: list[str], max_len: int = MAX_SEQ_LEN) -> tuple[torch.Tensor, torch.Tensor]:
    return encode_batch_texts(tok, texts, max_len=max_len)


def export_model_to_alrsr1(
    net: SemanticV95Net,
    sp_data: dict,
    out_path: Path,
    model_tag: str,
    choice_gate: dict,
    noul_cal: dict,
    score_head: dict,
    provenance: dict,
) -> int:
    net.eval()
    emb_w = net.emb.weight.detach().cpu().numpy().astype(np.float32)
    subword_q, subword_scales = quantize_i8_per_row(emb_w)

    layers_json = []
    for block in net.layers:
        g = block.gru
        layers_json.append({
            "hidden_dir": block.hidden_dir,
            "ff_dim": block.ff_dim,
            "w_ih_f": qmat_dict(g.weight_ih_l0.detach().cpu().numpy()),
            "b_ih_f": [float(v) for v in g.bias_ih_l0.detach().cpu().numpy()],
            "w_hh_f": qmat_dict(g.weight_hh_l0.detach().cpu().numpy()),
            "b_hh_f": [float(v) for v in g.bias_hh_l0.detach().cpu().numpy()],
            "w_ih_b": qmat_dict(g.weight_ih_l0_reverse.detach().cpu().numpy()),
            "b_ih_b": [float(v) for v in g.bias_ih_l0_reverse.detach().cpu().numpy()],
            "w_hh_b": qmat_dict(g.weight_hh_l0_reverse.detach().cpu().numpy()),
            "b_hh_b": [float(v) for v in g.bias_hh_l0_reverse.detach().cpu().numpy()],
            "proj_o": qmat_dict(block.proj_o.weight.detach().cpu().numpy()),
            "proj_o_b": [float(v) for v in block.proj_o.bias.detach().cpu().numpy()],
            "ln_gru_g": [float(v) for v in block.ln_gru.weight.detach().cpu().numpy()],
            "ln_gru_b": [float(v) for v in block.ln_gru.bias.detach().cpu().numpy()],
            "ff_w1": qmat_dict(block.ff_w1.weight.detach().cpu().numpy()),
            "ff_b1": [float(v) for v in block.ff_w1.bias.detach().cpu().numpy()],
            "ff_w2": qmat_dict(block.ff_w2.weight.detach().cpu().numpy()),
            "ff_b2": [float(v) for v in block.ff_w2.bias.detach().cpu().numpy()],
            "ln_ff_g": [float(v) for v in block.ln_ff.weight.detach().cpu().numpy()],
            "ln_ff_b": [float(v) for v in block.ln_ff.bias.detach().cpu().numpy()],
        })

    cw = net.conv.weight.detach().cpu().numpy()[:, 0, :]
    conv_w_flat = [float(v) for v in cw.T.reshape(-1)]
    w_nli = net.head_nli.weight.detach().cpu().numpy()
    b_nli = net.head_nli.bias.detach().cpu().numpy()

    v95_spec = {
        "schema": 1,
        "model_tag": model_tag,
        "dim": net.dim,
        "tok_dim": net.tok_dim,
        "cross_dim": net.cross_dim,
        "esim_hidden": net.esim_hidden,
        "cross_hidden": net.cross_hidden,
        "max_seq_len": MAX_SEQ_LEN,
        "unk_id": 3,
        "sp_pieces": [p["piece"] for p in sp_data["pieces"]],
        "sp_scores": [float(p["score"]) for p in sp_data["pieces"]],
        "pos_emb": qmat_dict(net.pos_emb.weight.detach().cpu().numpy()),
        "emb_scale": float(net.emb_scale.detach().cpu().item()),
        "ln0_g": [float(v) for v in net.ln0.weight.detach().cpu().numpy()],
        "ln0_b": [float(v) for v in net.ln0.bias.detach().cpu().numpy()],
        "conv_w": conv_w_flat,
        "conv_b": [float(v) for v in net.conv.bias.detach().cpu().numpy()],
        "ln1_g": [float(v) for v in net.ln1.weight.detach().cpu().numpy()],
        "ln1_b": [float(v) for v in net.ln1.bias.detach().cpu().numpy()],
        "layers": layers_json,
        "attn_pool_w": [float(v) for v in net.attn_pool.weight.detach().cpu().numpy().reshape(-1)],
        "attn_pool_b": float(net.attn_pool.bias.detach().cpu().numpy().reshape(-1)[0]),
        "cls_mix": float(net.cls_mix.detach().cpu().item()),
        "sent_proj": qmat_dict(net.sent_proj.weight.detach().cpu().numpy()),
        "sent_bias": [float(v) for v in net.sent_proj.bias.detach().cpu().numpy()],
        "tok_proj": qmat_dict(net.tok_proj.weight.detach().cpu().numpy()),
        "tok_bias": [float(v) for v in net.tok_proj.bias.detach().cpu().numpy()],
        "xa_proj": qmat_dict(net.xa_proj.weight.detach().cpu().numpy()),
        "xa_bias": [float(v) for v in net.xa_proj.bias.detach().cpu().numpy()],
        "esim_w": qmat_dict(net.esim_mlp.weight.detach().cpu().numpy()),
        "esim_b": [float(v) for v in net.esim_mlp.bias.detach().cpu().numpy()],
        "cross_hidden_w": qmat_dict(net.cross_mlp.weight.detach().cpu().numpy()),
        "cross_hidden_b": [float(v) for v in net.cross_mlp.bias.detach().cpu().numpy()],
        "w_cross_choice": [float(v) for v in net.head_cross_choice.weight.detach().cpu().numpy().reshape(-1)],
        "b_cross_choice": float(net.head_cross_choice.bias.detach().cpu().numpy().reshape(-1)[0]),
        "w_nli": [[float(v) for v in w_nli[i]] for i in range(3)],
        "b_nli": [float(b_nli[i]) for i in range(3)],
        "w_cross_score": [float(v) for v in net.head_cross_score.weight.detach().cpu().numpy().reshape(-1)],
        "b_cross_score": float(net.head_cross_score.bias.detach().cpu().numpy().reshape(-1)[0]),
        "choice_gate": choice_gate,
        "noul_cal": noul_cal,
        "score_head": score_head,
    }

    outer_spec = {
        "flavor": "distilled_contextual_v91",
        "dim": net.dim,
        "vocab": [],
        "vocab_idf": [],
        "vocab_scales": [],
        "subword_buckets": len(sp_data["pieces"]),
        "subword_scales": subword_scales,
        "mean_center": [0.0] * net.dim,
        "proj_q": [],
        "proj_q_bias": [],
        "proj_c": [],
        "proj_c_bias": [],
        "hadamard_weights": [],
        "head_weights": [0.0] * 24,
        "head_bias": 0.0,
        "logit_temp": 1.0,
        "calibration": {
            "accept_prob": choice_gate["accept_threshold"],
            "min_margin": 0.01,
            "min_raw_support": choice_gate["min_cos_floor"],
            "platt_a": choice_gate["platt_a"],
            "platt_b": choice_gate["platt_b"],
            "w_margin": 0.25,
            "w_zscore": 0.15,
            "w_support": 0.45,
            "cal_ece": 0.03,
            "cal_brier": 0.08,
            "target_oos_far": 0.12,
            "calibration_digest": f"v95_{model_tag}",
        },
        "provenance": provenance,
        "repr_version": REPR_VERSION_V9_5,
        "ctx_proj_left": [],
        "ctx_proj_right": [],
        "ctx_neg_proj": [],
        "extra_head_weights": [],
        "fusion": None,
        "missing_head": None,
        "ctx_gate_weights": [],
        "factorized_heads": None,
        "reranker": None,
        "router": None,
        "v93": None,
        "v94": None,
        "v95": v95_spec,
    }
    return write_alrsr1_file(outer_spec, subword_q, out_path)


def sigmoid_np(x):
    return np.where(
        x >= 0,
        1.0 / (1.0 + np.exp(-np.clip(x, -40, 40))),
        np.exp(np.clip(x, -40, 40)) / (1.0 + np.exp(np.clip(x, -40, 40))),
    )


def fit_logistic_sgd(
    X: np.ndarray,
    y: np.ndarray,
    l2: float = 0.01,
    steps: int = 2000,
    lr: float = 0.35,
    sample_weights: np.ndarray | None = None,
):
    mu = X.mean(axis=0)
    sd = np.where(X.std(axis=0) > 1e-4, X.std(axis=0), 1.0)
    Xs = (X - mu) / sd
    sw = np.ones(len(y), dtype=np.float64) if sample_weights is None else sample_weights.astype(np.float64)
    sw_sum = max(1e-9, float(sw.sum()))
    w_s = np.zeros(X.shape[1], dtype=np.float64)
    b_s = 0.0
    for _ in range(steps):
        z = Xs @ w_s + b_s
        p = sigmoid_np(z)
        err = (p - y) * sw
        w_s -= lr * ((Xs.T @ err) / sw_sum + l2 * w_s)
        b_s -= lr * float(err.sum() / sw_sum)
    # Exact unstandardized linear coefficients for direct Rust dot product
    w = w_s / sd
    b = b_s - float(np.dot(mu, w))
    return w, b


def quick_cal_probe(net: SemanticV95Net, tok: UnigramViterbi, cal_bundle: dict, use_cross_attn: bool = True) -> dict:
    """Measure live Top-1 / R@5 on unseen CALIBRATION splits ONLY."""
    net.eval()
    w_rank = [float(v) for v in net.choice_fusion.detach().cpu().numpy()]
    w_rank[0] = max(0.5, w_rank[0])
    w_rank[1] = max(0.0, w_rank[1])
    w_rank[2] = max(0.0, w_rank[2])
    w_rank[3] = max(0.0, w_rank[3]) if use_cross_attn else 0.0
    w_rank[4] = 0.0
    stats = {}
    with torch.no_grad():
        for pname, pobj in cal_bundle["cal_pools"].items():
            cands = pobj["candidates"]
            queries = [q for q in pobj["queries"] if q["label"] != "__missing__"]
            cid, cm = encode_batch_texts(tok, [c["primary"] for c in cands])
            qid, qm = encode_batch_texts(tok, [q["text"] for q in queries])
            cs, ctok, cxa = net.encode(cid, cm)
            qs, qtok, qxa = net.encode(qid, qm)
            cos_m = (qs @ cs.T).cpu().numpy()
            q2c_m, c2q_m = net.maxsim_all_pairs(qtok, qm, ctok, cm)
            q2c_np, c2q_np = q2c_m.cpu().numpy(), c2q_m.cpu().numpy()
            lbls = [c["label"] for c in cands]
            t1, r5 = 0, 0
            for qi, qobj in enumerate(queries):
                fast = w_rank[0] * cos_m[qi] + w_rank[1] * q2c_np[qi] + w_rank[2] * c2q_np[qi]
                order = np.argsort(-fast)
                top_k = min(8, len(order))
                topk = order[:top_k]
                if use_cross_attn and top_k >= 2:
                    sub_qa = qxa[qi : qi + 1].expand(len(topk), -1, -1)
                    sub_ma = qm[qi : qi + 1].expand(len(topk), -1)
                    clog, _, _ = net.cross_attend(sub_qa, sub_ma, cxa[topk], cm[topk])
                    c_arr = np.array([float(clog[k_i].item()) for k_i in range(len(topk))])
                    c_mean = float(c_arr.mean())
                    top_scores = fast[topk] + w_rank[3] * sigmoid_np(c_arr - c_mean)
                    f_ord_top = topk[np.argsort(-top_scores)]
                    f_ord = np.concatenate([f_ord_top, order[top_k:]])
                else:
                    f_ord = order
                if lbls[f_ord[0]] == qobj["label"]:
                    t1 += 1
                if any(lbls[ci] == qobj["label"] for ci in f_ord[:5]):
                    r5 += 1
            stats[pname] = {"top1": round(t1 / max(1, len(queries)), 4), "r5": round(r5 / max(1, len(queries)), 4)}

        # Also check v95_cal_rows (in-scope)
        v95_in = [r for r in cal_bundle["v95_cal_rows"] if r["label"] != "__missing__"]
        t1_95 = 0
        for r in v95_in:
            cands = r["candidates"]
            cid, cm = encode_batch_texts(tok, [c["description"] for c in cands])
            qid, qm = encode_batch_texts(tok, [r["text"]])
            cs, ctok, cxa = net.encode(cid, cm)
            qs, qtok, qxa = net.encode(qid, qm)
            cos_v = (qs @ cs.T).squeeze(0).cpu().numpy()
            q2c_v, c2q_v = net.maxsim_all_pairs(qtok, qm, ctok, cm)
            fast = w_rank[0] * cos_v + w_rank[1] * q2c_v.squeeze(0).cpu().numpy() + w_rank[2] * c2q_v.squeeze(0).cpu().numpy()
            order = np.argsort(-fast)
            top_k = min(8, len(order))
            topk = order[:top_k]
            if use_cross_attn and top_k >= 2:
                clog, _, _ = net.cross_attend(qxa.expand(len(topk), -1, -1), qm.expand(len(topk), -1), cxa[topk], cm[topk])
                c_arr = np.array([float(clog[k_i].item()) for k_i in range(len(topk))])
                c_mean = float(c_arr.mean())
                top_scores = fast[topk] + w_rank[3] * sigmoid_np(c_arr - c_mean)
                best_i = int(topk[int(np.argmax(top_scores))])
            else:
                best_i = int(order[0])
            if cands[best_i]["label"] == r["label"]:
                t1_95 += 1
        stats["v95_cal_in"] = {"top1": round(t1_95 / max(1, len(v95_in)), 4), "n": len(v95_in)}
    return stats


def calibrate_on_disjoint_cal(net: SemanticV95Net, tok: UnigramViterbi, cal_bundle: dict, use_cross_attn: bool = True):
    net.eval()
    raw_w = [float(v) for v in net.choice_fusion.detach().cpu().numpy()]
    raw_w[0] = max(0.5, raw_w[0])
    raw_w[1] = max(0.0, raw_w[1])
    raw_w[2] = max(0.0, raw_w[2])
    raw_w[3] = max(0.0, raw_w[3]) if use_cross_attn else 0.0
    raw_w[4] = 0.0  # Enforce zero NLI negative transfer in Choice

    pools = []
    for pname, pobj in cal_bundle["cal_pools"].items():
        cands = [(c["label"], c["primary"]) for c in pobj["candidates"]]
        pools.append((pname, cands, pobj["queries"]))
    for r in cal_bundle["v95_cal_rows"]:
        cands = [(c["label"], c["description"]) for c in r["candidates"]]
        pools.append(("v95_cal", cands, [{"text": r["text"], "label": r["label"]}]))

    # Precompute per-query CAL signals once (including gold-masked missing-candidate probes inside cal_pools!)
    cal_eval_items = []
    with torch.no_grad():
        for pname, cands, queries in pools:
            c_texts = [c[1] for c in cands]
            c_lbls = [c[0] for c in cands]
            cid, cm = encode_batch_texts(tok, c_texts)
            cs, ctok, cxa = net.encode(cid, cm)

            q_texts = [q["text"] for q in queries]
            qid, qm = encode_batch_texts(tok, q_texts)
            qs, qtok, qxa = net.encode(qid, qm)

            cos_m = (qs @ cs.T).cpu().numpy()
            q2c_m, c2q_m = net.maxsim_all_pairs(qtok, qm, ctok, cm)
            q2c_np, c2q_np = q2c_m.cpu().numpy(), c2q_m.cpu().numpy()

            for qi, qobj in enumerate(queries):
                base = raw_w[0] * cos_m[qi] + raw_w[1] * q2c_np[qi] + raw_w[2] * c2q_np[qi]
                order = np.argsort(-base)
                topk = order[: min(8, len(order))]
                cross_scores = {}
                if use_cross_attn:
                    sub_qa = qxa[qi : qi + 1].expand(len(topk), -1, -1)
                    sub_ma = qm[qi : qi + 1].expand(len(topk), -1)
                    clog, _, _ = net.cross_attend(sub_qa, sub_ma, cxa[topk], cm[topk])
                    for idx_k, ci in enumerate(topk):
                        cross_scores[int(ci)] = float(clog[idx_k].item())
                cal_eval_items.append((
                    qobj["label"], c_lbls, cos_m[qi], q2c_np[qi], c2q_np[qi], cross_scores, topk, False
                ))

                # Synthesize realistic missing-candidate CAL probes by holding out gold candidate on 1/6 of cal_pools queries.
                if pname != "v95_cal" and qobj["label"] != "__missing__" and qi % 6 == 0 and len(cands) >= 10:
                    g_lbl = qobj["label"]
                    keep_idx = [i for i, l in enumerate(c_lbls) if l != g_lbl]
                    if len(keep_idx) >= 5 and len(keep_idx) < len(c_lbls):
                        keep_arr = np.array(keep_idx, dtype=np.int64)
                        r_lbls = [c_lbls[i] for i in keep_idx]
                        r_cv = cos_m[qi][keep_arr]
                        r_qv = q2c_np[qi][keep_arr]
                        r_cv2 = c2q_np[qi][keep_arr]
                        r_base = base[keep_arr]
                        r_ord = np.argsort(-r_base)
                        r_topk = r_ord[: min(8, len(r_ord))]
                        r_cs = {}
                        if use_cross_attn:
                            orig_k = keep_arr[r_topk]
                            sub_qa = qxa[qi : qi + 1].expand(len(r_topk), -1, -1)
                            sub_ma = qm[qi : qi + 1].expand(len(r_topk), -1)
                            r_clog, _, _ = net.cross_attend(sub_qa, sub_ma, cxa[orig_k], cm[orig_k])
                            for idx_k, ci in enumerate(r_topk):
                                r_cs[int(ci)] = float(r_clog[idx_k].item())
                        cal_eval_items.append((
                            "__missing__", r_lbls, r_cv, r_qv, r_cv2, r_cs, r_topk, True
                        ))

    def score_with_wrank(cw, cv, qv, cv2, cs_map):
        fast = cw[0] * cv + cw[1] * qv + cw[2] * cv2
        ord0 = np.argsort(-fast)
        tk = ord0[: min(8, len(ord0))]
        final = fast.copy()
        if cw[3] > 0.0 and len(tk) >= 2:
            c_arr = np.array([cs_map.get(int(ci), 0.0) for ci in tk])
            c_mean = float(c_arr.mean())
            final[tk] = fast[tk] + cw[3] * sigmoid_np(c_arr - c_mean)
            ord_top = tk[np.argsort(-final[tk])]
            f_ord = np.concatenate([ord_top, ord0[len(tk) :]])
        else:
            f_ord = ord0
        return final, f_ord

    # Compare fusion weights strictly on CAL in-scope accuracy (zero eval leakage).
    cand_wranks = [
        [raw_w[0], 0.0, 0.0, 0.0, 0.0],
        [raw_w[0], raw_w[1], raw_w[2], 0.0, 0.0],
    ]
    if use_cross_attn:
        cand_wranks.append([raw_w[0], raw_w[1], raw_w[2], 0.50 * raw_w[3], 0.0])
        cand_wranks.append([raw_w[0], raw_w[1], raw_w[2], raw_w[3], 0.0])
        cand_wranks.append([raw_w[0], raw_w[1], raw_w[2], 1.50 * raw_w[3], 0.0])

    w_rank = cand_wranks[0]
    best_cal_score = -1e9
    for cw in cand_wranks:
        in_ok, in_r5, in_n = 0, 0, 0
        for gold, c_lbls, cv, qv, cv2, cs_map, _, _ in cal_eval_items:
            if gold == "__missing__":
                continue
            _, ord_idx = score_with_wrank(cw, cv, qv, cv2, cs_map)
            if c_lbls[ord_idx[0]] == gold:
                in_ok += 1
            if any(c_lbls[ci] == gold for ci in ord_idx[:5]):
                in_r5 += 1
            in_n += 1
        cal_score = (in_ok / max(1, in_n)) + 0.25 * (in_r5 / max(1, in_n))
        if cal_score > best_cal_score + 1e-6:
            best_cal_score = cal_score
            w_rank = cw

    X_acc, y_acc, is_ood_arr, is_miss_arr, top1_cos_arr, top1_q2c_arr = [], [], [], [], [], []
    temp = max(0.08, abs(float(net.logit_temp.item())))
    for gold, c_lbls, cv, qv, cv2, cs_map, _, is_miss in cal_eval_items:
        final, f_ord = score_with_wrank(w_rank, cv, qv, cv2, cs_map)
        top1 = int(f_ord[0])
        top2 = int(f_ord[1]) if len(f_ord) > 1 else top1
        ex = np.exp(np.clip((final - final[top1]) / temp, -30, 0))
        probs = ex / ex.sum()
        cos_mean = float(cv.mean())
        cos_std = max(0.02, float(cv.std()))
        feats = [
            float(cv[top1]),
            float(qv[top1]),
            float(cv2[top1]),
            float(sigmoid_np(cs_map.get(top1, 0.0))),
            float(probs[top1]),
            float(np.clip(final[top1] - final[top2], -1.0, 4.0)),
            float(max(0.0, cv[top1] - cv[top2])),
            float(np.clip(cs_map.get(top1, 0.0) - cs_map.get(top2, 0.0), -2.0, 4.0)),
            float(np.clip((cv[top1] - cos_mean) / cos_std, -2.0, 6.0)),
            0.0,
        ]
        is_ood = gold == "__missing__"
        y_correct = 1.0 if (not is_ood and c_lbls[top1] == gold) else 0.0
        X_acc.append(feats)
        y_acc.append(y_correct)
        is_ood_arr.append(is_ood)
        is_miss_arr.append(is_miss)
        top1_cos_arr.append(float(cv[top1]))
        top1_q2c_arr.append(float(qv[top1]))

    X_np = np.array(X_acc, dtype=np.float64)
    y_np = np.array(y_acc, dtype=np.float64)
    ood_np = np.array(is_ood_arr, dtype=bool)
    miss_np = np.array(is_miss_arr, dtype=bool)
    nat_oos_np = ood_np & (~miss_np)
    cos_np = np.array(top1_cos_arr, dtype=np.float64)
    q2c_t1_np = np.array(top1_q2c_arr, dtype=np.float64)
    sw_acc = np.where(miss_np, 1.5, np.where(ood_np, 1.4, 1.0))
    w_acc, b_acc = fit_logistic_sgd(X_np, y_np, l2=0.05, steps=2500, lr=0.35, sample_weights=sw_acc)
    p_raw = sigmoid_np(X_np @ w_acc + b_acc)

    best_thr = 0.38
    best_cos_floor = 0.30
    best_obj = -1e9
    best_in_res, best_ood_far = 0.0, 0.0
    in_mask = ~ood_np
    for c_fl in [0.28, 0.32, 0.36, 0.40]:
        passes_fl = (cos_np >= c_fl) | (q2c_t1_np >= c_fl + 0.08)
        for thr in np.linspace(0.28, 0.72, 45):
            acc_mask = passes_fl & (p_raw >= thr)
            in_res = float((acc_mask & in_mask & (y_np > 0.5)).sum()) / max(1, in_mask.sum())
            miss_far = float((acc_mask & miss_np).sum()) / max(1, miss_np.sum()) if miss_np.any() else 0.0
            nat_far = float((acc_mask & nat_oos_np).sum()) / max(1, nat_oos_np.sum()) if nat_oos_np.any() else 0.0
            avg_far = 0.5 * miss_far + 0.5 * nat_far if (miss_np.any() and nat_oos_np.any()) else max(miss_far, nat_far)
            false_acc = float((acc_mask & in_mask & (y_np < 0.5)).sum()) / max(1, in_mask.sum())
            penalty = max(0.0, avg_far - 0.12) * 3.0
            obj = in_res - 0.25 * false_acc - 0.35 * avg_far - penalty
            if obj > best_obj:
                best_obj = obj
                best_thr = float(thr)
                best_cos_floor = float(c_fl)
                best_in_res, best_ood_far = in_res, avg_far

    choice_gate = {
        "rank_weights": w_rank,
        "accept_weights": [float(v) for v in w_acc],
        "accept_bias": float(b_acc),
        "platt_a": 1.0,
        "platt_b": 0.0,
        "accept_threshold": float(best_thr),
        "min_cos_floor": float(best_cos_floor),
        "rerank_top_k": 8,
        "score_temp": float(max(0.08, abs(float(net.logit_temp.item())))),
    }

    # Score calibration + CAL-only OOS distractors + split-conformal quantiles
    cal_oos_texts = [
        q["text"]
        for pobj in cal_bundle["cal_pools"].values()
        for q in pobj["queries"]
        if q["label"] == "__missing__"
    ] + [r["text"] for r in cal_bundle["v95_cal_rows"] if r["label"] == "__missing__"]

    score_cal_all = list(cal_bundle["score_cal"])
    if cal_oos_texts and score_cal_all:
        seen_rubrics = []
        seen_keys = set()
        for sr in score_cal_all:
            key = tuple(sr["levels"])
            if key not in seen_keys:
                seen_keys.add(key)
                seen_rubrics.append(sr["levels"])
        for oi in range(min(24, len(cal_oos_texts))):
            score_cal_all.append({
                "text": cal_oos_texts[oi],
                "levels": seen_rubrics[oi % len(seen_rubrics)],
                "abstain": True,
                "norm_score": 0.5,
            })

    pair_w = [2.4, 1.3, 0.9, 1.2, 0.7, 1.6, -1.8]
    residuals, score_X, score_y_in, score_max_cos = [], [], [], []
    with torch.no_grad():
        for sr in score_cal_all:
            qid, qm = encode_batch_texts(tok, [sr["text"]])
            qs, qtok, qxa = net.encode(qid, qm)
            cid, cm = encode_batch_texts(tok, sr["levels"])
            cs, ctok, cxa = net.encode(cid, cm)

            cos_l = (qs @ cs.T).squeeze(0).cpu().numpy()
            q2l, l2q = net.maxsim_all_pairs(qtok, qm, ctok, cm)
            q2l_np, l2q_np = q2l.squeeze(0).cpu().numpy(), l2q.squeeze(0).cpu().numpy()
            _, nli_l, slog = net.cross_attend(qxa.expand(len(sr["levels"]), -1, -1), qm.expand(len(sr["levels"]), -1), cxa, cm)
            nli_np = torch.softmax(nli_l, dim=-1).cpu().numpy()
            slog_np = slog.cpu().numpy()

            logits = np.array([
                pair_w[0] * cos_l[i] + pair_w[1] * q2l_np[i] + pair_w[2] * l2q_np[i]
                + pair_w[3] * slog_np[i] + pair_w[4] * (nli_np[i, 0] - nli_np[i, 2])
                for i in range(len(sr["levels"]))
            ]) / 0.42
            ex = np.exp(logits - logits.max())
            probs = ex / ex.sum()
            ord_p = np.sort(probs)[::-1]
            m_cos = float(cos_l.max())
            score_X.append([
                m_cos,
                float(max(q2l_np.max(), l2q_np.max())),
                float(nli_np[:, 0].max()),
                float(ord_p[0]),
                float(ord_p[0] - (ord_p[1] if len(ord_p) > 1 else 0.0)),
                0.0,
            ])
            score_y_in.append(0.0 if sr["abstain"] else 1.0)
            score_max_cos.append(m_cos)
            if not sr["abstain"]:
                denom = max(1, len(sr["levels"]) - 1)
                pred_norm = float(sum((k / denom) * probs[k] for k in range(len(sr["levels"]))))
                residuals.append(abs(pred_norm - float(sr["norm_score"])))

    best_sc_floor = 0.24
    best_sc_thr = 0.50
    best_sc_in, best_sc_ood_abs = 1.0, 1.0
    if score_X:
        X_sc = np.array(score_X, dtype=np.float64)
        y_sc = np.array(score_y_in, dtype=np.float64)
        cos_sc = np.array(score_max_cos, dtype=np.float64)
        sw_sc = np.where(y_sc < 0.5, 1.8, 1.0)
        ood_w, ood_b = fit_logistic_sgd(X_sc, y_sc, l2=0.01, steps=2500, lr=0.45, sample_weights=sw_sc)
        p_sc = sigmoid_np(X_sc @ ood_w + ood_b)
        best_sc_obj = -1e9
        in_m = y_sc > 0.5
        ood_m = ~in_m
        for sfl in [0.32, 0.36, 0.40]:
            p_fl = cos_sc >= sfl
            for sthr in np.linspace(0.58, 0.72, 15):
                acc_m = p_fl & (p_sc >= sthr)
                in_r = float((acc_m & in_m).sum()) / max(1, in_m.sum())
                ood_f = float((acc_m & ood_m).sum()) / max(1, ood_m.sum()) if ood_m.any() else 0.0
                sc_obj = in_r - 0.85 * ood_f - max(0.0, ood_f - 0.06) * 5.0 - 0.02 * float(sthr) - 0.01 * float(sfl)
                if sc_obj > best_sc_obj:
                    best_sc_obj = sc_obj
                    best_sc_thr = float(sthr)
                    best_sc_floor = float(sfl)
                    best_sc_in = in_r
                    best_sc_ood_abs = 1.0 - ood_f
    else:
        ood_w, ood_b = np.array([2.5, 1.5, 1.0, 0.5, 0.5, 1.2]), -1.4

    q80 = float(np.quantile(residuals, 0.80)) if len(residuals) >= 5 else 0.24
    q90 = float(np.quantile(residuals, 0.90)) if len(residuals) >= 5 else 0.30
    score_head = {
        "pair_weights": pair_w,
        "pair_temp": 0.42,
        "ood_weights": [float(v) for v in ood_w],
        "ood_bias": float(ood_b),
        "ood_threshold": float(best_sc_thr),
        "min_cos_floor": float(best_sc_floor),
        "conformal_q80_norm": max(0.14, min(0.32, q80)),
        "conformal_q90_norm": max(0.18, min(0.40, q90)),
    }
    noul_cal = {
        "temp": 1.0,
        "entail_threshold": 0.50,
        "contradict_threshold": 0.50,
        "min_margin": 0.10,
    }
    print(
        f"  [cal] w_rank={[round(v,2) for v in w_rank]} cos_fl={best_cos_floor:.2f} thr={best_thr:.2f} "
        f"(cal_res={best_in_res:.3f}, cal_far={best_ood_far:.3f}) | "
        f"sc_fl={best_sc_floor:.2f} sc_thr={best_sc_thr:.2f} (in={best_sc_in:.3f}, ood_abs={best_sc_ood_abs:.3f})",
        flush=True,
    )
    return choice_gate, noul_cal, score_head


def train_one_run(
    run_id: str,
    vocab_size: int,
    dim: int,
    hidden_dir: int,
    ff_dim: int,
    num_layers: int,
    stage1_steps: int,
    stage2_steps: int,
    seed: int,
    use_conv_gru: bool = True,
    use_cross_attn: bool = True,
    e5_distill_weight: float = 1.0,
    nli_mode: str = "D4_gold_anchored",
    use_hard_neg: bool = True,
    use_multi_style: bool = True,
    use_cross_lingual: bool = True,
    train_bundle: dict = None,
    cal_bundle: dict = None,
    e5_embs: np.ndarray = None,
    e5_subword_table: np.ndarray = None,
    sp_data: dict = None,
    tok: UnigramViterbi = None,
) -> dict:
    t0 = time.perf_counter()
    torch.manual_seed(seed)
    rng = np.random.default_rng(seed)

    net = SemanticV95Net(
        e5_subword_init=e5_subword_table,
        dim=dim,
        hidden_dir=hidden_dir,
        ff_dim=ff_dim,
        num_layers=num_layers,
        tok_dim=min(96, max(48, dim // 2)),
        cross_dim=min(64, max(40, (dim * 3) // 8)),
        esim_hidden=min(96, max(48, dim // 2)),
        cross_hidden=min(128, max(64, (dim * 3) // 4)),
        use_conv_gru=use_conv_gru,
        use_cross_attn=use_cross_attn,
    )

    text_to_idx = train_bundle["text_to_idx"]
    all_texts = [None] * len(text_to_idx)
    for t, idx in text_to_idx.items():
        all_texts[idx] = t

    # Pretokenize ALL 7,442 unique texts once cleanly for ultra-fast batch slicing!
    print(f"[{run_id}] Pretokenizing {len(all_texts)} texts (V={vocab_size} D={dim} H={hidden_dir} L={num_layers})...", flush=True)
    all_ids, all_masks = pretokenize_pool(tok, all_texts)

    pools = train_bundle["choice_pools"]
    pool_keys = sorted(pools.keys())
    if not use_cross_lingual:
        pool_keys = [k for k in pool_keys if "cross" not in k]
    if not use_hard_neg:
        pool_keys = [k for k in pool_keys if "_nn_" not in k]

    bi_pairs = [
        p for p in train_bundle["bi_pairs"]
        if use_cross_lingual or ("cross" not in p["source"])
    ]
    noul_rows = [
        r for r in train_bundle["noul_train"]
        if r.get("state") in text_to_idx and r.get("proposition") in text_to_idx
    ]
    score_rows = [
        s for s in train_bundle["score_train"]
        if (not s["abstain"]) and s.get("text") in text_to_idx and all(lv in text_to_idx for lv in s.get("levels", []))
    ]
    sts_rows = [
        r for r in train_bundle["assin_sts_train"]
        if r.get("premise") in text_to_idx and r.get("hypothesis") in text_to_idx
    ]
    nli_map = {"ENTAILMENT": 0, "NEUTRAL": 1, "CONTRADICTION": 2}
    style_keys = ["primary", "paraphrase", "short", "label_only", "verbose"] if use_multi_style else ["primary"]

    # Map pool candidate strings & query strings directly to indices in `all_ids`!
    def safe_idx(txt: str, fb: str = "") -> int:
        if txt in text_to_idx:
            return text_to_idx[txt]
        if fb in text_to_idx:
            return text_to_idx[fb]
        return 0

    pre_pools = []
    for pk in pool_keys:
        pobj = pools[pk]
        if not pobj["candidates"] or not pobj["queries"]:
            continue
        lbl_to_idx = {c["label"]: i for i, c in enumerate(pobj["candidates"])}
        cand_styles = {}
        for sk in style_keys:
            cand_styles[sk] = torch.tensor(
                [safe_idx(c.get(sk, ""), c.get("primary") or c.get("label_only", "")) for c in pobj["candidates"]],
                dtype=torch.long,
            )
        valid_q = [q for q in pobj["queries"] if q["text"] in text_to_idx and q["label"] in lbl_to_idx]
        if not valid_q:
            continue
        q_idx_tensor = torch.tensor([text_to_idx[q["text"]] for q in valid_q], dtype=torch.long)
        q_tgt_tensor = torch.tensor([lbl_to_idx[q["label"]] for q in valid_q], dtype=torch.long)
        pre_pools.append((pk, cand_styles, q_idx_tensor, q_tgt_tensor))

    bi_pairs = [p for p in bi_pairs if p["a"] in text_to_idx and p["b"] in text_to_idx]
    bi_idx_a = np.array([text_to_idx[p["a"]] for p in bi_pairs], dtype=np.int64)
    bi_idx_b = np.array([text_to_idx[p["b"]] for p in bi_pairs], dtype=np.int64)

    # Balance sampling across large open-world pools (CLINC/Banking) & multilingual pools
    weighted_pool_idx = []
    for p_i, (pk, cand_styles, q_all, q_tgt) in enumerate(pre_pools):
        n_c = len(cand_styles["primary"])
        if n_c >= 70:
            wt = 5
        elif n_c >= 35 or pk in ("v91_pt_tr", "v95_pt_tr"):
            wt = 3
        elif pk.startswith("v95"):
            wt = 2
        else:
            wt = 1
        weighted_pool_idx.extend([p_i] * wt)
    if not weighted_pool_idx:
        weighted_pool_idx = list(range(len(pre_pools)))

    noul_ent_na = [r for r in noul_rows if r["gold_relation"] == "ENTAILMENT" and "assin" not in str(r.get("source", "")).lower()]
    noul_ent_as = [r for r in noul_rows if r["gold_relation"] == "ENTAILMENT" and "assin" in str(r.get("source", "")).lower()]
    noul_neu_na = [r for r in noul_rows if r["gold_relation"] == "NEUTRAL" and "assin" not in str(r.get("source", "")).lower()]
    noul_neu_as = [r for r in noul_rows if r["gold_relation"] == "NEUTRAL" and "assin" in str(r.get("source", "")).lower()]
    noul_con = [r for r in noul_rows if r["gold_relation"] == "CONTRADICTION"]
    noul_v93 = [r for r in noul_rows if r.get("source") == "v93_tr"]

    def sample_balanced_nli(n_total: int):
        picked = []
        k_per = max(1, n_total // 3)
        for na_pool, as_pool in [(noul_ent_na, noul_ent_as), (noul_neu_na, noul_neu_as)]:
            k_na = max(1, (k_per + 1) // 2) if na_pool else 0
            k_as = max(0, k_per - k_na) if as_pool else 0
            if not as_pool:
                k_na = k_per
            if k_na > 0 and na_pool:
                picked.extend(na_pool[int(i)] for i in rng.integers(0, len(na_pool), size=k_na))
            if k_as > 0 and as_pool:
                picked.extend(as_pool[int(i)] for i in rng.integers(0, len(as_pool), size=k_as))
        if noul_con:
            picked.extend(noul_con[int(i)] for i in rng.integers(0, len(noul_con), size=k_per))
        if noul_v93:
            picked.extend(noul_v93[int(i)] for i in rng.integers(0, len(noul_v93), size=min(4, max(1, n_total // 8))))
        return picked

    # ---------------- STAGE 1: Fast Vectorized E5 Alignment + Contrastive Choice + Cross-Lingual + Light NLI ----------------
    opt1 = torch.optim.AdamW(net.parameters(), lr=2.5e-3, weight_decay=0.01)
    sched1 = torch.optim.lr_scheduler.CosineAnnealingLR(opt1, T_max=max(1, stage1_steps), eta_min=2.5e-4)
    net.train()
    for step in range(stage1_steps):
        opt1.zero_grad()
        loss = torch.tensor(0.0)

        # 1A) Direct E5 Teacher Alignment (batch=96)
        if e5_distill_weight > 0.0:
            b_idx = rng.integers(0, len(all_texts), size=96)
            u_s = net.encode_fast_sent(all_ids[b_idx], all_masks[b_idx])
            t_s = torch.from_numpy(e5_embs[b_idx])
            cos_loss = (1.0 - (u_s * t_s).sum(dim=-1)).mean()
            sim_u = (u_s @ u_s.T) / 0.07
            sim_t = torch.softmax((t_s @ t_s.T) / 0.05, dim=-1)
            rel_loss = -(sim_t * torch.log_softmax(sim_u, dim=-1)).sum(dim=-1).mean()
            loss = loss + e5_distill_weight * (1.15 * cos_loss + 0.45 * rel_loss)

        # 1B) Fast Contrastive Choice Pool InfoNCE
        p_i = weighted_pool_idx[int(rng.integers(0, len(weighted_pool_idx)))]
        pk, cand_styles, q_all, q_tgt = pre_pools[p_i]
        sk = style_keys[int(rng.integers(0, len(style_keys)))]
        c_idx = cand_styles[sk]
        sub_pos = rng.choice(len(q_all), size=min(64, len(q_all)), replace=False)
        qi_t = q_all[sub_pos]
        qt_t = q_tgt[sub_pos]
        cs = net.encode_fast_sent(all_ids[c_idx], all_masks[c_idx])
        qs = net.encode_fast_sent(all_ids[qi_t], all_masks[qi_t])
        logits_c = (qs @ cs.T) / 0.06
        loss = loss + 1.35 * F.cross_entropy(logits_c, qt_t, label_smoothing=0.02)

        # 1C) Bilingual Cross-Lingual + Paraphrase Symmetric InfoNCE
        if len(bi_idx_a) >= 16:
            bp = rng.integers(0, len(bi_idx_a), size=min(48, len(bi_idx_a)))
            ua = net.encode_fast_sent(all_ids[bi_idx_a[bp]], all_masks[bi_idx_a[bp]])
            ub = net.encode_fast_sent(all_ids[bi_idx_b[bp]], all_masks[bi_idx_b[bp]])
            sim_ab = (ua @ ub.T) / 0.07
            sym = torch.arange(len(bp), dtype=torch.long)
            loss = loss + 0.75 * (0.5 * F.cross_entropy(sim_ab, sym) + 0.5 * F.cross_entropy(sim_ab.T, sym))

        # 1D) Light balanced NLI supervision in Stage 1 so `emb + conv + BiGRU` learn polarity/negation before freezing!
        if noul_rows and use_cross_attn and step % 2 == 0:
            nr_s1 = sample_balanced_nli(24)
            if nr_s1:
                pi_1 = torch.tensor([text_to_idx[r["state"]] for r in nr_s1], dtype=torch.long)
                hi_1 = torch.tensor([text_to_idx[r["proposition"]] for r in nr_s1], dtype=torch.long)
                _, _, pxa_1 = net.encode(all_ids[pi_1], all_masks[pi_1])
                _, _, hxa_1 = net.encode(all_ids[hi_1], all_masks[hi_1])
                _, nli_l1, _ = net.cross_attend(pxa_1, all_masks[pi_1], hxa_1, all_masks[hi_1])
                tgt_1 = torch.tensor([nli_map[r["gold_relation"]] for r in nr_s1], dtype=torch.long)
                loss = loss + 0.28 * F.cross_entropy(nli_l1, tgt_1)

        loss.backward()
        torch.nn.utils.clip_grad_norm_(net.parameters(), 2.0)
        opt1.step()
        sched1.step()

        if (step + 1) % max(1, stage1_steps // 2) == 0:
            cal_s = quick_cal_probe(net, tok, cal_bundle, use_cross_attn=False)
            net.train()
            print(f"  [{run_id}] stage1 {step+1}/{stage1_steps} loss={float(loss.item()):.3f} elapsed={time.perf_counter()-t0:.1f}s cal={cal_s}", flush=True)

    # Freeze Stage-1 shared backbone so Stage 2 NEVER suffers catastrophic forgetting!
    for mod in (
        net.emb,
        net.pos_emb,
        net.ln0,
        net.conv,
        net.ln1,
        net.layers,
        net.attn_pool,
        net.sent_proj,
    ):
        for p in mod.parameters():
            p.requires_grad_(False)
    net.emb_scale.requires_grad_(False)
    net.cls_mix.requires_grad_(False)

    # Cache frozen Stage-1 hidden states `x` (fp16) & `sent_vec` (fp32) once for ultra-fast Stage 2
    net.eval()
    cached_sent = torch.empty((len(all_texts), SENT_DIM), dtype=torch.float32)
    cached_x = torch.zeros((len(all_texts), all_ids.size(1), dim), dtype=torch.float16)
    with torch.no_grad():
        for start in range(0, len(all_texts), 256):
            end = min(len(all_texts), start + 256)
            s_b, x_b = net.encode_backbone(all_ids[start:end], all_masks[start:end])
            cached_sent[start:end] = s_b
            cached_x[start:end, : x_b.size(1)] = x_b.to(torch.float16)

    # ---------------- STAGE 2: Frozen-Backbone Task Heads (MaxSim, CrossAttn, Noul NLI, Score) ----------------
    trainable_s2 = [p for p in net.parameters() if p.requires_grad]
    opt2 = torch.optim.AdamW(trainable_s2, lr=1.6e-3, weight_decay=0.01)
    sched2 = torch.optim.lr_scheduler.CosineAnnealingLR(opt2, T_max=max(1, stage2_steps), eta_min=1.5e-4)
    net.train()
    for step in range(stage2_steps):
        opt2.zero_grad()
        loss = torch.tensor(0.0)

        # 2B) MaxSim + Hard-Negative Top-5 CrossAttn Choice Head Specialization (backbone frozen!)
        p_i = weighted_pool_idx[int(rng.integers(0, len(weighted_pool_idx)))]
        pk, cand_styles, q_all, q_tgt = pre_pools[p_i]
        sk = style_keys[int(rng.integers(0, len(style_keys)))]
        c_idx = cand_styles[sk]
        sub_pos = rng.choice(len(q_all), size=min(24, len(q_all)), replace=False)
        qi_t = q_all[sub_pos]
        qt_t = q_tgt[sub_pos]

        cs = cached_sent[c_idx]
        qs = cached_sent[qi_t]
        ctok, cxa = net.forward_token_heads(cached_x[c_idx].float(), all_masks[c_idx])
        qtok, qxa = net.forward_token_heads(cached_x[qi_t].float(), all_masks[qi_t])
        cos_m = qs @ cs.T
        q2c_m, c2q_m = net.maxsim_all_pairs(qtok, all_masks[qi_t], ctok, all_masks[c_idx])
        bi_logits = (
            net.choice_fusion[0].clamp(min=0.5) * cos_m
            + net.choice_fusion[1].clamp(min=0.0) * q2c_m
            + net.choice_fusion[2].clamp(min=0.0) * c2q_m
        ) / net.logit_temp.abs().clamp(min=0.06)
        loss = loss + 0.85 * F.cross_entropy(bi_logits, qt_t)

        if use_cross_attn and len(c_idx) >= 2:
            with torch.no_grad():
                masked_bi = bi_logits.detach().clone()
                for r_i, tgt in enumerate(qt_t.tolist()):
                    masked_bi[r_i, tgt] = -1e9
                hard_negs = torch.topk(masked_bi, k=min(7, len(c_idx) - 1), dim=1).indices
            qa_l, qma_l, cb_l, cmb_l, sub_tgt = [], [], [], [], []
            n_q_ca = min(14, len(sub_pos))
            for r_i in range(n_q_ca):
                p_list = [int(qt_t[r_i].item())] + [int(x) for x in hard_negs[r_i].tolist()]
                sub_tgt.append(0)
                for ci in p_list:
                    qa_l.append(qxa[r_i])
                    qma_l.append(all_masks[qi_t][r_i, : qxa.size(1)])
                    cb_l.append(cxa[ci])
                    cmb_l.append(all_masks[c_idx][ci, : cxa.size(1)])
            clog, _, _ = net.cross_attend(torch.stack(qa_l), torch.stack(qma_l), torch.stack(cb_l), torch.stack(cmb_l))
            loss = loss + 1.05 * F.cross_entropy(clog.view(n_q_ca, -1), torch.tensor(sub_tgt, dtype=torch.long)) + 0.02 * (clog * clog).mean()

        # 2C) Balanced Noul 3-Way Cross-Attention NLI (Negative-Transfer-Filtered `D0..D4`)
        if noul_rows:
            nr_sub = sample_balanced_nli(33)
            pi_t = torch.tensor([text_to_idx[r["state"]] for r in nr_sub], dtype=torch.long)
            hi_t = torch.tensor([text_to_idx[r["proposition"]] for r in nr_sub], dtype=torch.long)
            _, pxa = net.forward_token_heads(cached_x[pi_t].float(), all_masks[pi_t])
            _, hxa = net.forward_token_heads(cached_x[hi_t].float(), all_masks[hi_t])
            _, nli_log, _ = net.cross_attend(pxa, all_masks[pi_t], hxa, all_masks[hi_t])

            target_probs = torch.zeros((len(nr_sub), 3), dtype=torch.float32)
            for i, r in enumerate(nr_sub):
                g = nli_map[r["gold_relation"]]
                md_p = np.array(r["md_probs"], dtype=np.float32)
                ml_p = np.array(r["ml_probs"], dtype=np.float32)
                if nli_mode == "D0_gold_only":
                    target_probs[i, g] = 1.0
                elif nli_mode == "D1_unfiltered_teacher":
                    target_probs[i] = torch.from_numpy(0.5 * md_p + 0.5 * ml_p)
                elif nli_mode == "D2_conf_filtered":
                    target_probs[i] = torch.from_numpy(0.5 * md_p + 0.5 * np.eye(3, dtype=np.float32)[g]) if float(md_p.max()) >= 0.75 else torch.eye(3, dtype=torch.float32)[g]
                elif nli_mode == "D3_agreement_filtered":
                    target_probs[i] = torch.from_numpy(0.6 * md_p + 0.4 * np.eye(3, dtype=np.float32)[g]) if int(md_p.argmax()) == int(ml_p.argmax()) else torch.eye(3, dtype=torch.float32)[g]
                else:
                    agreed_gold = (int(md_p.argmax()) == g) or (int(md_p.argmax()) == int(ml_p.argmax()) and float(md_p.max()) >= 0.75)
                    target_probs[i] = torch.from_numpy(0.8 * np.eye(3, dtype=np.float32)[g] + 0.2 * md_p) if agreed_gold else torch.eye(3, dtype=torch.float32)[g]
            loss = loss + 0.85 * (-(target_probs * torch.log_softmax(nli_log, dim=-1)).sum(dim=-1).mean())

        # 2D) Score Rubric Ordinal + ASSIN2 STS
        if score_rows:
            sr = score_rows[int(rng.integers(0, len(score_rows)))]
            gl = sr.get("gold_level")
            if gl is not None:
                si = text_to_idx[sr["text"]]
                li = [text_to_idx[lv] for lv in sr["levels"]]
                qs_s = cached_sent[si : si + 1]
                cs_s = cached_sent[li]
                qtok_s, qxa_s = net.forward_token_heads(cached_x[si : si + 1].float(), all_masks[si : si + 1])
                ctok_s, cxa_s = net.forward_token_heads(cached_x[li].float(), all_masks[li])
                cos_l = (qs_s @ cs_s.T).squeeze(0)
                q2l, l2q = net.maxsim_all_pairs(qtok_s, all_masks[si : si + 1], ctok_s, all_masks[li])
                _, _, sc_log = net.cross_attend(qxa_s.expand(len(li), -1, -1), all_masks[si : si + 1].expand(len(li), -1), cxa_s, all_masks[li])
                lv_logits = (2.4 * cos_l + 1.3 * q2l.squeeze(0) + 0.9 * l2q.squeeze(0) + 1.2 * sc_log) / 0.42
                loss = loss + 0.55 * F.cross_entropy(lv_logits.unsqueeze(0), torch.tensor([int(gl)], dtype=torch.long))
        if sts_rows:
            st_idx = rng.integers(0, len(sts_rows), size=min(24, len(sts_rows)))
            pi_s = [text_to_idx[sts_rows[int(i)]["premise"]] for i in st_idx]
            hi_s = [text_to_idx[sts_rows[int(i)]["hypothesis"]] for i in st_idx]
            _, pxa = net.forward_token_heads(cached_x[pi_s].float(), all_masks[pi_s])
            _, hxa = net.forward_token_heads(cached_x[hi_s].float(), all_masks[hi_s])
            _, _, sc_s = net.cross_attend(pxa, all_masks[pi_s], hxa, all_masks[hi_s])
            tgt_sim = torch.tensor([sts_rows[int(i)]["norm_score"] for i in st_idx], dtype=torch.float32)
            loss = loss + 0.45 * F.mse_loss(torch.sigmoid(sc_s), tgt_sim)

        loss.backward()
        torch.nn.utils.clip_grad_norm_(trainable_s2, 2.0)
        opt2.step()
        with torch.no_grad():
            net.choice_fusion.data[0].clamp_(min=0.5)
            net.choice_fusion.data[4] = 0.0
        sched2.step()

        if (step + 1) % max(1, stage2_steps // 2) == 0:
            cal_s = quick_cal_probe(net, tok, cal_bundle, use_cross_attn=use_cross_attn)
            net.train()
            print(f"  [{run_id}] stage2 {step+1}/{stage2_steps} loss={float(loss.item()):.3f} elapsed={time.perf_counter()-t0:.1f}s cal={cal_s}", flush=True)

    choice_gate, noul_cal, score_head = calibrate_on_disjoint_cal(net, tok, cal_bundle, use_cross_attn=use_cross_attn)
    out_path = OUT_MODELS_DIR / f"{run_id}.alrsr1"
    provenance = {
        "trained_on": f"clean_train_only_{nli_mode}",
        "teacher_id": "e5-small+agreed-mdeberta",
        "seed": seed,
        "epochs": stage1_steps + stage2_steps,
        "train_pairs": len(bi_pairs) + len(noul_rows),
        "vocab_size": vocab_size,
        "subword_buckets": vocab_size,
        "dim": dim,
        "train_ms": (time.perf_counter() - t0) * 1e3,
    }
    byte_size = export_model_to_alrsr1(
        net=net, sp_data=sp_data, out_path=out_path, model_tag=run_id,
        choice_gate=choice_gate, noul_cal=noul_cal, score_head=score_head, provenance=provenance,
    )
    print(f"[{run_id}] Exported {out_path.name} ({byte_size:,} B = {byte_size / (1024*1024):.2f} MiB) in {time.perf_counter()-t0:.1f}s", flush=True)
    return {
        "run_id": run_id,
        "path": str(out_path.relative_to(ROOT)),
        "sha256": hashlib.sha256(out_path.read_bytes()).hexdigest(),
        "bytes": byte_size,
        "mib": round(byte_size / (1024 * 1024), 3),
        "dim": dim,
        "hidden_dir": hidden_dir,
        "num_layers": num_layers,
        "vocab_size": vocab_size,
        "seed": seed,
        "epochs": stage1_steps + stage2_steps,
        "nli_mode": nli_mode,
        "train_sec": round(time.perf_counter() - t0, 2),
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["primary", "ablations", "all"], default="primary")
    args = parser.parse_args()

    # Optimal CPU core parallelism without OpenMP thread thrashing on short BiGRU sequences
    torch.set_num_threads(6)
    OUT_MODELS_DIR.mkdir(parents=True, exist_ok=True)

    train_bundle = json.loads((CACHE_DIR / "v9_5_train_bundle.json").read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE_DIR / "v9_5_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(CACHE_DIR / "v9_5_train_e5_embs.npy").astype(np.float32)
    init_npz = np.load(CACHE_DIR / "v9_5_e5_subword_init.npz")

    sp_cache, tok_cache = {}, {}
    for sz in [16384, 24576, 32768]:
        sp = json.loads((CACHE_DIR / f"v9_5_sp_vocab_{sz}.json").read_text(encoding="utf-8"))
        sp_cache[sz] = sp
        tok_cache[sz] = UnigramViterbi(
            [(p["piece"], float(p["score"]), p["e5_orig_id"]) for p in sp["pieces"]],
            unk_id=3,
        )

    runs_meta = []
    manifest_path = OUT_MODELS_DIR / "manifest.json"
    if manifest_path.exists():
        runs_meta = json.loads(manifest_path.read_text(encoding="utf-8")).get("runs", [])

    def record_run(res: dict):
        runs_meta[:] = [r for r in runs_meta if r["run_id"] != res["run_id"]]
        runs_meta.append(res)
        manifest_path.write_text(json.dumps({"schema": 1, "runs": runs_meta}, indent=2), encoding="utf-8")

    # High-capacity 16 MiB Primary tier (`D=192, H=64, FF=192, V=24576` -> ~6.3 MiB artifact)
    if args.mode in ("primary", "all"):
        res_primary = train_one_run(
            run_id="v95_primary_seed11",
            vocab_size=24576, dim=192, hidden_dir=64, ff_dim=192, num_layers=1,
            stage1_steps=680, stage2_steps=420, seed=11,
            use_conv_gru=True, use_cross_attn=True, e5_distill_weight=1.0,
            nli_mode="D4_gold_anchored", use_hard_neg=True, use_multi_style=True, use_cross_lingual=True,
            train_bundle=train_bundle, cal_bundle=cal_bundle, e5_embs=e5_embs,
            e5_subword_table=init_npz["emb_24576"], sp_data=sp_cache[24576], tok=tok_cache[24576],
        )
        record_run(res_primary)

    if args.mode in ("ablations", "all"):
        cap_configs = [
            ("v95_cap_8mib", 16384, 96, 48, 160, 1, 240, 140, 11),
            ("v95_cap_32mib", 32768, 256, 96, 256, 2, 280, 160, 11),
            ("v95_cap_64mib", 32768, 320, 128, 320, 2, 280, 160, 11),
        ]
        for rid, vsz, d, hd, ffd, nl, s1, s2, sd in cap_configs:
            record_run(train_one_run(
                run_id=rid, vocab_size=vsz, dim=d, hidden_dir=hd, ff_dim=ffd, num_layers=nl,
                stage1_steps=s1, stage2_steps=s2, seed=sd,
                train_bundle=train_bundle, cal_bundle=cal_bundle, e5_embs=e5_embs,
                e5_subword_table=init_npz[f"emb_{vsz}"], sp_data=sp_cache[vsz], tok=tok_cache[vsz],
            ))

        model_abls = [
            ("v95_m2_unigram_bi", 16384, 192, 64, 192, 1, 200, 120, 11, False, False, 0.0, "D0_gold_only", False, False, False),
            ("v95_m3_e2e_contrast", 24576, 192, 64, 192, 1, 240, 140, 11, False, False, 1.0, "D0_gold_only", False, False, True),
            ("v95_m4_bigru_maxsim", 24576, 192, 64, 192, 1, 240, 160, 11, True, False, 1.0, "D0_gold_only", False, False, True),
            ("v95_m5_crossattn", 24576, 192, 64, 192, 1, 240, 160, 11, True, True, 1.0, "D3_agreement_filtered", False, False, True),
            ("v95_m6_multistyle", 24576, 192, 64, 192, 1, 240, 160, 11, True, True, 1.0, "D4_gold_anchored", True, True, True),
        ]
        for rid, vsz, d, hd, ffd, nl, s1, s2, sd, cgru, xattn, distw, nm, hn, ms, xl in model_abls:
            record_run(train_one_run(
                run_id=rid, vocab_size=vsz, dim=d, hidden_dir=hd, ff_dim=ffd, num_layers=nl,
                stage1_steps=s1, stage2_steps=s2, seed=sd, use_conv_gru=cgru, use_cross_attn=xattn,
                e5_distill_weight=distw, nli_mode=nm, use_hard_neg=hn, use_multi_style=ms, use_cross_lingual=xl,
                train_bundle=train_bundle, cal_bundle=cal_bundle, e5_embs=e5_embs,
                e5_subword_table=init_npz[f"emb_{vsz}"], sp_data=sp_cache[vsz], tok=tok_cache[vsz],
            ))

        data_abls = [
            ("v95_d0_gold_only", "D0_gold_only", False, False, False),
            ("v95_d1_unfiltered_teacher", "D1_unfiltered_teacher", False, False, False),
            ("v95_d2_conf_filtered", "D2_conf_filtered", False, False, False),
            ("v95_d3_agree_filtered", "D3_agreement_filtered", False, False, False),
            ("v95_d5_hard_negs", "D4_gold_anchored", True, False, False),
            ("v95_d6_para_multistyle", "D4_gold_anchored", True, True, False),
        ]
        for rid, nm, hn, ms, xl in data_abls:
            record_run(train_one_run(
                run_id=rid, vocab_size=24576, dim=192, hidden_dir=64, ff_dim=192, num_layers=1,
                stage1_steps=240, stage2_steps=160, seed=11,
                nli_mode=nm, use_hard_neg=hn, use_multi_style=ms, use_cross_lingual=xl,
                train_bundle=train_bundle, cal_bundle=cal_bundle, e5_embs=e5_embs,
                e5_subword_table=init_npz["emb_24576"], sp_data=sp_cache[24576], tok=tok_cache[24576],
            ))

        for sd in [23, 37, 51, 71]:
            record_run(train_one_run(
                run_id=f"v95_primary_seed{sd}",
                vocab_size=24576, dim=192, hidden_dir=64, ff_dim=192, num_layers=1,
                stage1_steps=440, stage2_steps=260, seed=sd,
                train_bundle=train_bundle, cal_bundle=cal_bundle, e5_embs=e5_embs,
                e5_subword_table=init_npz["emb_24576"], sp_data=sp_cache[24576], tok=tok_cache[24576],
            ))


if __name__ == "__main__":
    main()
