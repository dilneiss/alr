#!/usr/bin/env python3
"""
GPU-Accelerated Training, Ablation, Pareto Scaling, Multi-Seed Stability,
INT8 Simulation Calibration, and Pure-Rust ALRSR1 Export for ALR V9.6.

Authorized GPU usage:
- Strictly offline development / research training on local CUDA GPU (`bf16` / `fp32`).
- Exports standalone pure-Rust quantized `.alrsr1` (`REPR_VERSION_V9_6 = 7` / `REPR_VERSION_V9_5 = 6`)
  files executed 100% on CPU by `alr-models` / `alr-serve`.

Usage examples:
  .venv-gpu\\Scripts\\python.exe scripts\\v9_6_train_pytorch.py --mode screen
  .venv-gpu\\Scripts\\python.exe scripts\\v9_6_train_pytorch.py --mode pareto
  .venv-gpu\\Scripts\\python.exe scripts\\v9_6_train_pytorch.py --mode seeds
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import json
import math
import random
import re
import struct
import time
import unicodedata
from dataclasses import dataclass, asdict
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

ROOT = Path(r"D:\herd\alr")
CACHE_DIR = ROOT / "data" / "cache"
AUDIT_DIR = ROOT / "data" / "audit" / "v9"
OUT_DIR = ROOT / "data" / "datasets" / "dev_export" / "v9_6_cache"

SEMANTIC_REPR_MAGIC = b"ALRSR1\x00\x00"
SEMANTIC_REPR_VERSION = 1
REPR_VERSION_V9_5 = 6
REPR_VERSION_V9_6 = 7
MAX_SEQ_LEN = 64
SENT_DIM = 384


def fold_lower_ascii(s: str) -> str:
    nfkd = unicodedata.normalize("NFKD", s.lower())
    return "".join(ch for ch in nfkd if not unicodedata.combining(ch))


def normalize_for_unigram(text: str) -> str:
    """Bit-identical normalization matching Rust `normalize_for_unigram`."""
    out = []
    for ch in text:
        if ch in ("\r", "\n", "\t", "\u00a0", "\u2000", "\u2001", "\u2002", "\u2003",
                  "\u2004", "\u2005", "\u2006", "\u2007", "\u2008", "\u2009", "\u200a", "\u3000"):
            out.append(" ")
        elif ch in ("\u2018", "\u2019", "\u201b", "`", "\u00b4"):
            out.append("'")
        elif ch in ("\u201c", "\u201d", "\u201e"):
            out.append('"')
        elif ch in ("\u2013", "\u2014", "\u2212"):
            out.append("-")
        else:
            out.append(ch)
    s = re.sub(r" {2,}", " ", "".join(out)).strip()
    if not s:
        return ""
    return "▁" + s.replace(" ", "▁")


class UnigramViterbiFast:
    """Deterministic SentencePiece Unigram tokenizer matching Rust Viterbi bit-for-bit."""

    def __init__(self, sp_json_path: Path):
        raw = json.loads(sp_json_path.read_text(encoding="utf-8"))
        self.unk_id = int(raw.get("unk_id", 3))
        self.pieces: list[str] = [p["piece"] for p in raw["pieces"]]
        self.scores: list[float] = [float(p["score"]) for p in raw["pieces"]]
        self.piece_map: dict[str, tuple[int, float]] = {}
        self.max_len = 1
        for idx, (pc, sc) in enumerate(zip(self.pieces, self.scores)):
            if idx < 4:
                continue
            self.piece_map[pc] = (idx, sc)
            if len(pc) > self.max_len:
                self.max_len = len(pc)

    def encode_wrapped(self, text: str, max_seq_len: int = MAX_SEQ_LEN) -> tuple[list[int], int]:
        norm = normalize_for_unigram(text)
        n = len(norm)
        ids: list[int] = []
        if n > 0:
            neg_inf = -1e18
            dp = [neg_inf] * (n + 1)
            back = [(0, 1)] * (n + 1)
            dp[0] = 0.0
            for i in range(n):
                if dp[i] <= neg_inf * 0.5:
                    continue
                lim = min(n, i + self.max_len)
                for j in range(i + 1, lim + 1):
                    sub = norm[i:j]
                    hit = self.piece_map.get(sub)
                    if hit is not None:
                        cand = dp[i] + hit[1]
                        if cand > dp[j]:
                            dp[j] = cand
                            back[j] = (hit[0], j - i)
                # Unknown single-character fallback matches Rust Viterbi (`score = -10.0`)
                cand_u = dp[i] - 10.0
                if dp[i + 1] <= neg_inf * 0.5 or cand_u > dp[i + 1]:
                    if back[i + 1][0] == 0 or cand_u > dp[i + 1]:
                        dp[i + 1] = cand_u
                        back[i + 1] = (self.unk_id, 1)
            cur = n
            rev_ids = []
            while cur > 0:
                pid, plen = back[cur]
                rev_ids.append(pid)
                cur -= plen
            rev_ids.reverse()
            ids = rev_ids[: max_seq_len - 2]
        wrapped = [0] + ids + [2]
        seq_len = min(len(wrapped), max_seq_len)
        padded = wrapped[:seq_len] + [1] * (max_seq_len - seq_len)
        return padded, seq_len


def quantize_i8_per_row(w: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    if w.ndim == 1:
        w = w[None, :]
    max_abs = np.max(np.abs(w), axis=1)
    scales = np.where(max_abs > 1e-8, max_abs / 127.0, 1e-8).astype(np.float32)
    q = np.clip(np.round(w / scales[:, None]), -127, 127).astype(np.int8)
    return q, scales


def qmat_dict(w: np.ndarray) -> dict:
    q, scales = quantize_i8_per_row(w.astype(np.float32))
    return {
        "rows": int(q.shape[0]),
        "cols": int(q.shape[1]),
        "scales": [float(s) for s in scales],
        "data": base64.b64encode(q.tobytes()).decode("ascii"),
    }


def dequant_linear_module(w_tensor: torch.Tensor) -> torch.Tensor:
    w_np = w_tensor.detach().cpu().float().numpy()
    q, sc = quantize_i8_per_row(w_np)
    deq = q.astype(np.float32) * sc[:, None]
    return torch.from_numpy(deq).to(w_tensor.device)


def write_alrsr1_file(spec: dict, subword_q: np.ndarray, out_path: Path) -> int:
    meta_bytes = json.dumps(spec, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
    sw_bytes = subword_q.astype(np.int8).tobytes()
    section = struct.pack("<I", len(meta_bytes)) + meta_bytes + sw_bytes
    header = SEMANTIC_REPR_MAGIC + struct.pack("<HI", SEMANTIC_REPR_VERSION, len(section))
    payload = header + section
    digest = hashlib.sha256(payload).digest()
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(payload + digest)
    return out_path.stat().st_size


@dataclass
class RunConfig:
    name: str
    vocab_size: int = 24576
    dim: int = 256
    num_layers: int = 2
    hidden_dir: int = 96
    ff_dim: int = 512
    tok_dim: int = 64
    cross_dim: int = 64
    esim_hidden: int = 96
    cross_hidden: int = 128
    steps: int = 2000
    seed: int = 11
    lr: float = 2.4e-3
    w_e5_cos: float = 1.4
    w_e5_cent: float = 5.0
    w_e5_rel: float = 3.2
    w_e5_cr: float = 1.6
    w_wordpiece: float = 2.2
    w_unif: float = 0.0
    w_emb_anchor: float = 0.02
    w_choice: float = 1.45
    w_pair_app: float = 0.55
    w_noul: float = 2.20
    w_score: float = 1.35
    two_stage: bool = True
    use_v96_ext: bool = True
    enable_choice: bool = True
    enable_noul: bool = True
    enable_score: bool = True
    balance_clinc: bool = True


class ResidualBiGruBlock(nn.Module):
    def __init__(self, dim: int, hidden_dir: int, ff_dim: int):
        super().__init__()
        self.dim = dim
        self.hidden_dir = hidden_dir
        self.ff_dim = ff_dim
        self.gru = nn.GRU(dim, hidden_dir, num_layers=1, batch_first=True, bidirectional=True)
        self.proj_o = nn.Linear(2 * hidden_dir, dim)
        self.ln_gru = nn.LayerNorm(dim)
        self.ff1 = nn.Linear(dim, ff_dim)
        self.ff2 = nn.Linear(ff_dim, dim)
        self.ln_ff = nn.LayerNorm(dim)

    def forward(self, x: torch.Tensor, mask: torch.Tensor, lens_cpu: torch.Tensor) -> torch.Tensor:
        packed = nn.utils.rnn.pack_padded_sequence(
            x, lens_cpu, batch_first=True, enforce_sorted=False
        )
        out_packed, _ = self.gru(packed)
        out_seq, _ = nn.utils.rnn.pad_packed_sequence(
            out_packed, batch_first=True, total_length=x.shape[1]
        )
        x = self.ln_gru(x + self.proj_o(out_seq))
        ff = self.ff2(F.gelu(self.ff1(x), approximate="tanh"))
        x = self.ln_ff(x + ff)
        return x * mask.unsqueeze(-1)


class AlrV96Net(nn.Module):
    """GPU-trainable architecture structurally aligned 1:1 with Rust `SemanticV95Spec`."""

    def __init__(self, cfg: RunConfig, emb_init_e5: np.ndarray):
        super().__init__()
        self.cfg = cfg
        v, d = cfg.vocab_size, cfg.dim
        self.emb = nn.Embedding(v, d, padding_idx=1)
        self.emb_scale = nn.Parameter(torch.tensor(1.0))
        self.pos_emb = nn.Embedding(MAX_SEQ_LEN, d)

        # Initialize subword embeddings & sent_proj from orthonormal SVD of E5 subwords
        e5_t = torch.from_numpy(emb_init_e5[:v].astype(np.float32))
        e5_centered = e5_t - e5_t.mean(dim=0, keepdim=True)
        if d == SENT_DIM:
            proj_init = torch.eye(SENT_DIM, dtype=torch.float32)
            emb_w = e5_t.clone()
        else:
            # Randomized/thin SVD on [V, 384] -> Vh [384, 384]
            _, _, vh = torch.linalg.svd(e5_centered, full_matrices=False)
            proj_init = vh[:d, :].contiguous()  # [d, 384]
            emb_w = (e5_t @ proj_init.t()).contiguous()  # [V, d]
        emb_w[1].zero_()  # <pad>
        with torch.no_grad():
            self.emb.weight.copy_(emb_w)
        self.register_buffer("emb_anchor", emb_w.clone())

        self.ln0 = nn.LayerNorm(d)
        self.conv = nn.Conv1d(d, d, kernel_size=3, padding=1, groups=d)
        self.ln1 = nn.LayerNorm(d)

        self.layers = nn.ModuleList(
            [ResidualBiGruBlock(d, cfg.hidden_dir, cfg.ff_dim) for _ in range(cfg.num_layers)]
        )
        self.attn_pool = nn.Linear(d, 1)
        self.cls_mix = nn.Parameter(torch.tensor(0.35))

        self.sent_proj = nn.Linear(d, SENT_DIM)
        with torch.no_grad():
            self.sent_proj.weight.copy_(proj_init.t() if d < SENT_DIM else proj_init)
            self.sent_proj.bias.zero_()

        self.tok_proj = nn.Linear(d, cfg.tok_dim)
        self.xa_proj = nn.Linear(d, cfg.cross_dim)

        self.esim_lin = nn.Linear(4 * cfg.cross_dim, cfg.esim_hidden)
        self.cross_hidden_lin = nn.Linear(4 * cfg.esim_hidden, cfg.cross_hidden)

        if cfg.use_v96_ext:
            self.noul_xa_proj = nn.Linear(d, cfg.cross_dim)
            self.noul_esim_lin = nn.Linear(4 * cfg.cross_dim, cfg.esim_hidden)
            self.noul_cross_hidden_lin = nn.Linear(4 * cfg.esim_hidden, cfg.cross_hidden)
        else:
            self.noul_xa_proj = None
            self.noul_esim_lin = None
            self.noul_cross_hidden_lin = None

        self.head_choice = nn.Linear(cfg.cross_hidden, 1)
        self.head_pair_app = nn.Linear(cfg.cross_hidden, 1)
        self.head_nli = nn.Linear(cfg.cross_hidden, 3)
        self.head_score = nn.Linear(cfg.cross_hidden, 1)

        self.logit_temp = nn.Parameter(torch.tensor(math.log(22.0)))

        # Small residual initialization so step-0 representation starts right on E5 subspace.
        with torch.no_grad():
            self.pos_emb.weight.mul_(0.02)
            self.conv.weight.mul_(0.05)
            self.conv.bias.zero_()
            for blk in self.layers:
                blk.proj_o.weight.mul_(0.05)
                blk.proj_o.bias.zero_()
                blk.ff2.weight.mul_(0.05)
                blk.ff2.bias.zero_()

    def encode_batch(
        self,
        ids: torch.Tensor,
        seq_lens: torch.Tensor,
        lens_cpu: torch.Tensor | None = None,
        include_noul_xa: bool = False,
    ) -> tuple[torch.Tensor, ...]:
        """Encode `[B, L]` token IDs into contextual sentence, MaxSim, and ESIM cross vectors."""
        b, l = ids.shape
        arange_l = torch.arange(l, device=ids.device)
        mask = arange_l.unsqueeze(0) < seq_lens.unsqueeze(1)
        mask_f = mask.float()
        if lens_cpu is None:
            lens_cpu = seq_lens.detach().to("cpu", dtype=torch.int64)

        pos = self.pos_emb(arange_l).unsqueeze(0)
        x = self.ln0(self.emb(ids) * self.emb_scale + pos)
        x = x * mask_f.unsqueeze(-1)

        # Depthwise Conv1D (`t-1, t, t+1`) over active tokens
        conv_in = x.transpose(1, 2)
        c_out = self.conv(conv_in).transpose(1, 2)
        x = self.ln1(x + F.gelu(c_out, approximate="tanh")) * mask_f.unsqueeze(-1)

        for layer in self.layers:
            x = layer(x, mask_f, lens_cpu)

        # Masked attention pool + cls_mix
        pool_logits = self.attn_pool(x).squeeze(-1).masked_fill(~mask, -1e4)
        w = torch.softmax(pool_logits, dim=-1).unsqueeze(-1)
        pooled = (w * x).sum(dim=1) + self.cls_mix * x[:, 0, :]
        sent_vec = F.normalize(self.sent_proj(pooled), dim=-1, eps=1e-8)

        tok_vecs = F.normalize(self.tok_proj(x), dim=-1, eps=1e-8) * mask_f.unsqueeze(-1)
        xa_vecs = self.xa_proj(x) * mask_f.unsqueeze(-1)
        if include_noul_xa:
            noul_xa_vecs = (
                self.noul_xa_proj(x) * mask_f.unsqueeze(-1)
                if self.noul_xa_proj is not None
                else xa_vecs
            )
            return sent_vec, tok_vecs, xa_vecs, mask, noul_xa_vecs
        return sent_vec, tok_vecs, xa_vecs, mask

    def _esim_hidden(
        self,
        xa_a: torch.Tensor,
        mask_a: torch.Tensor,
        xa_b: torch.Tensor,
        mask_b: torch.Tensor,
        esim_lin: nn.Linear,
        cross_hidden_lin: nn.Linear,
        hc_drop: float = 0.0,
    ) -> torch.Tensor:
        """Compute bidirectional ESIM pooled representation using the specified trunk."""
        dx = xa_a.shape[-1]
        scale = 1.0 / math.sqrt(dx)
        attn_raw = torch.bmm(xa_a, xa_b.transpose(1, 2)) * scale  # [B, La, Lb]

        w_ab = torch.softmax(attn_raw.masked_fill(~mask_b.unsqueeze(1), -1e4), dim=-1)
        align_a = torch.bmm(w_ab, xa_b)  # [B, La, dx]
        pair_a = torch.cat([xa_a, align_a, (xa_a - align_a).abs(), xa_a * align_a], dim=-1)
        h_a = F.gelu(esim_lin(pair_a), approximate="tanh")
        ma_f = mask_a.float().unsqueeze(-1)
        len_a = ma_f.sum(dim=1).clamp(min=1.0)
        mean_a = (h_a * ma_f).sum(dim=1) / len_a
        max_a = h_a.masked_fill(~mask_a.unsqueeze(-1), -1e4).max(dim=1).values

        w_ba = torch.softmax(attn_raw.transpose(1, 2).masked_fill(~mask_a.unsqueeze(1), -1e4), dim=-1)
        align_b = torch.bmm(w_ba, xa_a)  # [B, Lb, dx]
        pair_b = torch.cat([xa_b, align_b, (xa_b - align_b).abs(), xa_b * align_b], dim=-1)
        h_b = F.gelu(esim_lin(pair_b), approximate="tanh")
        mb_f = mask_b.float().unsqueeze(-1)
        len_b = mb_f.sum(dim=1).clamp(min=1.0)
        mean_b = (h_b * mb_f).sum(dim=1) / len_b
        max_b = h_b.masked_fill(~mask_b.unsqueeze(-1), -1e4).max(dim=1).values

        pooled = torch.cat([mean_a, max_a, mean_b, max_b], dim=-1)
        hc = F.gelu(cross_hidden_lin(pooled), approximate="tanh")
        if hc_drop > 0.0 and self.training:
            hc = F.dropout(hc, p=hc_drop, training=True)
        return hc

    def cross_attend_batch(
        self,
        xa_a: torch.Tensor,
        mask_a: torch.Tensor,
        xa_b: torch.Tensor,
        mask_b: torch.Tensor,
        hc_drop: float = 0.0,
        use_noul_branch: bool = False,
        detach_pair_app: bool = False,
    ) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor, torch.Tensor]:
        """Exact ESIM cross-attention matching Rust `cross_attend_pair_full` (`maxsim`, `abs diff`, `gelu_tanh`)."""
        if use_noul_branch and self.noul_esim_lin is not None and self.noul_cross_hidden_lin is not None:
            hc = self._esim_hidden(
                xa_a, mask_a, xa_b, mask_b, self.noul_esim_lin, self.noul_cross_hidden_lin, hc_drop=hc_drop
            )
        else:
            hc = self._esim_hidden(
                xa_a, mask_a, xa_b, mask_b, self.esim_lin, self.cross_hidden_lin, hc_drop=hc_drop
            )
        pa_in = hc.detach() if detach_pair_app else hc
        return (
            self.head_choice(hc).squeeze(-1),
            self.head_pair_app(pa_in).squeeze(-1),
            self.head_nli(hc),
            self.head_score(hc).squeeze(-1),
        )


def maxsim_matrix(tok_q: torch.Tensor, mask_q: torch.Tensor, tok_c: torch.Tensor, mask_c: torch.Tensor) -> tuple[torch.Tensor, torch.Tensor]:
    """Compute `(ms_q2c, ms_c2q)` between `[B, Lq, td]` and `[B, Lc, td]`."""
    sim = torch.bmm(tok_q, tok_c.transpose(1, 2))  # [B, Lq, Lc]
    sim_masked_c = sim.masked_fill(~mask_c.unsqueeze(1), -1e4)
    row_max = sim_masked_c.max(dim=-1).values
    mq_f = mask_q.float()
    ms_q2c = (row_max * mq_f).sum(dim=-1) / mq_f.sum(dim=-1).clamp(min=1.0)

    sim_masked_q = sim.masked_fill(~mask_q.unsqueeze(-1), -1e4)
    col_max = sim_masked_q.max(dim=1).values
    mc_f = mask_c.float()
    ms_c2q = (col_max * mc_f).sum(dim=-1) / mc_f.sum(dim=-1).clamp(min=1.0)
    return ms_q2c, ms_c2q


def apply_quantized_weights_copy(src: AlrV96Net, dst: AlrV96Net) -> None:
    """Copy exact row-quantized INT8-dequantized weights into `dst` for zero-gap calibration."""
    with torch.no_grad():
        sw_q, sw_s = quantize_i8_per_row(src.emb.weight.detach().cpu().float().numpy())
        dst.emb.weight.copy_(torch.from_numpy(sw_q.astype(np.float32) * sw_s[:, None]).to(dst.emb.weight.device))
        dst.emb_scale.copy_(src.emb_scale)
        dst.pos_emb.weight.copy_(dequant_linear_module(src.pos_emb.weight))
        dst.ln0.weight.copy_(src.ln0.weight)
        dst.ln0.bias.copy_(src.ln0.bias)
        dst.conv.weight.copy_(src.conv.weight)
        dst.conv.bias.copy_(src.conv.bias)
        dst.ln1.weight.copy_(src.ln1.weight)
        dst.ln1.bias.copy_(src.ln1.bias)
        for sl, dl in zip(src.layers, dst.layers):
            for p_name in ("weight_ih_l0", "weight_hh_l0", "weight_ih_l0_reverse", "weight_hh_l0_reverse"):
                getattr(dl.gru, p_name).copy_(dequant_linear_module(getattr(sl.gru, p_name)))
            for p_name in ("bias_ih_l0", "bias_hh_l0", "bias_ih_l0_reverse", "bias_hh_l0_reverse"):
                getattr(dl.gru, p_name).copy_(getattr(sl.gru, p_name))
            for lin_name in ("proj_o", "ff1", "ff2"):
                getattr(dl, lin_name).weight.copy_(dequant_linear_module(getattr(sl, lin_name).weight))
                getattr(dl, lin_name).bias.copy_(getattr(sl, lin_name).bias)
            for ln_name in ("ln_gru", "ln_ff"):
                getattr(dl, ln_name).weight.copy_(getattr(sl, ln_name).weight)
                getattr(dl, ln_name).bias.copy_(getattr(sl, ln_name).bias)
        dst.attn_pool.weight.copy_(src.attn_pool.weight)
        dst.attn_pool.bias.copy_(src.attn_pool.bias)
        dst.cls_mix.copy_(src.cls_mix)
        for lin_name in ("sent_proj", "tok_proj", "xa_proj", "esim_lin", "cross_hidden_lin"):
            getattr(dst, lin_name).weight.copy_(dequant_linear_module(getattr(src, lin_name).weight))
            getattr(dst, lin_name).bias.copy_(getattr(src, lin_name).bias)
        if dst.noul_xa_proj is not None and src.noul_xa_proj is not None:
            for lin_name in ("noul_xa_proj", "noul_esim_lin", "noul_cross_hidden_lin"):
                getattr(dst, lin_name).weight.copy_(dequant_linear_module(getattr(src, lin_name).weight))
                getattr(dst, lin_name).bias.copy_(getattr(src, lin_name).bias)
        for lin_name in ("head_choice", "head_pair_app", "head_nli", "head_score"):
            getattr(dst, lin_name).weight.copy_(getattr(src, lin_name).weight)
            getattr(dst, lin_name).bias.copy_(getattr(src, lin_name).bias)


def softmax_rows(x: np.ndarray) -> np.ndarray:
    z = x - np.max(x, axis=-1, keepdims=True)
    e = np.exp(z)
    return e / np.sum(e, axis=-1, keepdims=True)


def fit_ridge_logistic(X: np.ndarray, y: np.ndarray, reg: float = 1.5, lr: float = 0.25, iters: int = 800, sample_w: np.ndarray | None = None) -> tuple[np.ndarray, float]:
    """Fit L2-regularized standardized balanced binary logistic regression without external deps."""
    d = X.shape[1]
    if len(X) == 0:
        return np.zeros(d, dtype=np.float64), 0.0
    mu = np.mean(X, axis=0)
    sd = np.where(np.std(X, axis=0) > 1e-4, np.std(X, axis=0), 1.0)
    Xs = (X - mu) / sd
    w_s = np.zeros(d, dtype=np.float64)
    b_s = 0.0
    if sample_w is None:
        pos_c = max(1, int(np.sum(y > 0.5)))
        neg_c = max(1, int(np.sum(y <= 0.5)))
        sw = np.where(y > 0.5, 0.5 / pos_c, 0.5 / neg_c) * len(y)
    else:
        sw = sample_w
    sw_norm = sw / max(1e-9, float(np.sum(sw)))
    reg_eff = reg / max(1, len(y))
    for step in range(iters):
        z = np.clip(Xs @ w_s + b_s, -30.0, 30.0)
        p = 1.0 / (1.0 + np.exp(-z))
        err = (p - y) * sw_norm
        gw = Xs.T @ err + reg_eff * w_s
        gb = float(np.sum(err))
        step_lr = lr / (1.0 + 0.0015 * step)
        w_s -= step_lr * gw
        b_s -= step_lr * gb
    w = w_s / sd
    b = float(b_s - np.sum(w_s * mu / sd))
    return w, b


def encode_strings_eval(
    net: AlrV96Net,
    tok: UnigramViterbiFast,
    texts: list[str],
    device: torch.device,
    batch_size: int = 256,
    noul_xa_out: dict | None = None,
):
    """Return dict text -> `(sent_vec [384], tok_vecs [L, td], xa_vecs [L, xd], seq_len)` cleanly."""
    uniq = list(dict.fromkeys(texts))
    ids_list = []
    lens_list = []
    for t in uniq:
        p_ids, sl = tok.encode_wrapped(t, MAX_SEQ_LEN)
        ids_list.append(p_ids)
        lens_list.append(sl)
    ids_t = torch.tensor(ids_list, dtype=torch.long)
    lens_t = torch.tensor(lens_list, dtype=torch.long)
    out = {}
    net.eval()
    with torch.no_grad():
        for start in range(0, len(uniq), batch_size):
            bi = ids_t[start : start + batch_size].to(device)
            bl_cpu = lens_t[start : start + batch_size]
            bl = bl_cpu.to(device)
            if noul_xa_out is not None:
                sv, tv, xv, _, nxv = net.encode_batch(bi, bl, lens_cpu=bl_cpu, include_noul_xa=True)
                nxv_np = nxv.cpu().float().numpy()
            else:
                sv, tv, xv, _ = net.encode_batch(bi, bl, lens_cpu=bl_cpu)
                nxv_np = None
            sv_np = sv.cpu().float().numpy()
            tv_np = tv.cpu().float().numpy()
            xv_np = xv.cpu().float().numpy()
            sl_np = bl_cpu.numpy()
            for j, t in enumerate(uniq[start : start + batch_size]):
                l = int(sl_np[j])
                out[t] = (sv_np[j], tv_np[j, :l], xv_np[j, :l], l)
                if nxv_np is not None:
                    noul_xa_out[t] = nxv_np[j, :l]
    return out


def calibrate_quantized_model(
    qnet: AlrV96Net,
    tok: UnigramViterbiFast,
    cfg: RunConfig,
    train_texts: list[str],
    cal_bundle: dict,
    device: torch.device,
) -> dict:
    """Calibrate Choice (V96 K-invariant gate + V95 fallback), Noul, and Score strictly on `cal_bundle`."""
    # 1. Compute stratified train-corpus student mean vector (`sent_mean`) for centering cosine
    base_slice = train_texts[: min(17891, len(train_texts))]
    stride_s = max(1, len(base_slice) // 3600)
    sample_txts = base_slice[::stride_s][:3600]
    tr_enc = encode_strings_eval(qnet, tok, sample_txts, device)
    sent_mat = np.stack([tr_enc[t][0] for t in sample_txts])
    sent_mean = sent_mat.mean(axis=0).astype(np.float32) if cfg.use_v96_ext else np.zeros(SENT_DIM, dtype=np.float32)

    def centered_cos_vec(q_sv: np.ndarray, c_svs: np.ndarray) -> np.ndarray:
        if not cfg.use_v96_ext:
            return c_svs @ q_sv
        dq = q_sv - sent_mean
        dc = c_svs - sent_mean[None, :]
        nq = float(np.linalg.norm(dq))
        nc = np.linalg.norm(dc, axis=1)
        raw = c_svs @ q_sv
        denom = np.maximum(nq * nc, 1e-12)
        cc = (dc @ dq) / denom
        valid = (nq > 1e-6) & (nc > 1e-6)
        return np.where(valid, np.clip(cc, -1.0, 1.0), raw)

    # 2. Collect ALL calibration strings
    cal_strings: list[str] = []
    episodes = []  # {"text": str, "cands": [(lbl, desc)], "gold_lbl": str|None, "missing": bool}

    all_cal_cands: list[tuple[str, str]] = []
    for pname, pool in cal_bundle["cal_pools"].items():
        cands = [(c["label"], c["primary"]) for c in pool["candidates"]]
        all_cal_cands.extend(cands)
        for q in pool["queries"]:
            ql = q.get("label")
            miss = ql is None or ql == "__missing__"
            episodes.append({"text": q["text"], "cands": cands, "gold_lbl": None if miss else ql, "missing": miss, "src": pname})
    for row in cal_bundle.get("v95_cal_rows", []) + cal_bundle.get("v96_cal_rows", []) + cal_bundle.get("multi_k_cal_rows", []):
        cands = [(c["label"], c.get("description") or c.get("primary") or c["label"]) for c in row["candidates"]]
        miss = bool(row.get("missing_expected", False)) or row.get("label") in (None, "__missing__")
        episodes.append({"text": row["text"], "cands": cands, "gold_lbl": None if miss else row["label"], "missing": miss, "src": row.get("id", "cal")})

    # Synthesize clean K=80, K=120, K=150 missing episodes solely from existing calibration pools
    # so large-K extreme-value inflation is directly calibrated without touching any eval split.
    rng_cal = np.random.default_rng(cfg.seed + 909)
    dedup_cands = []
    seen_cd = set()
    for lbl, dsc in all_cal_cands:
        if dsc not in seen_cd:
            seen_cd.add(dsc)
            dedup_cands.append((lbl, dsc))
    miss_eps = [ep for ep in episodes if ep["missing"]]
    for mi in range(min(48, len(miss_eps))):
        src_ep = miss_eps[(mi * 7) % len(miss_eps)]
        k_tgt = (80, 120, 150)[mi % 3]
        base_set = {d for _, d in src_ep["cands"]}
        big_cands = list(src_ep["cands"])
        order_d = rng_cal.permutation(len(dedup_cands))
        for di in order_d:
            cand_p = dedup_cands[int(di)]
            if cand_p[1] not in base_set:
                base_set.add(cand_p[1])
                big_cands.append((f"dk_{len(big_cands)}_{cand_p[0]}", cand_p[1]))
            if len(big_cands) >= k_tgt:
                break
        episodes.append({"text": src_ep["text"], "cands": big_cands, "gold_lbl": None, "missing": True, "src": f"cal_bigk_{k_tgt}"})

    for ep in episodes:
        cal_strings.append(ep["text"])
        for _, d in ep["cands"]:
            cal_strings.append(d)
    for item in cal_bundle.get("noul_cal", []):
        cal_strings.extend([item["state"], item["proposition"]])
    for item in cal_bundle.get("score_cal", []):
        cal_strings.append(item["text"])
        cal_strings.extend(item["rubric"]["levels"])

    nx_map: dict = {}
    enc_map = encode_strings_eval(qnet, tok, cal_strings, device, noul_xa_out=nx_map)

    # Helper to batch cross-attention cleanly
    def run_cross_pairs(pairs: list[tuple[str, str]]) -> tuple[np.ndarray, np.ndarray, np.ndarray, np.ndarray]:
        if not pairs:
            z0 = np.zeros(0, dtype=np.float32)
            return z0, z0, np.zeros((0, 3), dtype=np.float32), z0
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
                    _, _, xa1, l1 = enc_map[ta]
                    _, _, xa2, l2 = enc_map[tb]
                    xa_a[j, :l1] = torch.from_numpy(xa1).to(device)
                    xa_b[j, :l2] = torch.from_numpy(xa2).to(device)
                    m_a[j, :l1] = True
                    m_b[j, :l2] = True
                c_l, p_l, n_l, s_l = qnet.cross_attend_batch(xa_a, m_a, xa_b, m_b, use_noul_branch=False)
                if qnet.noul_esim_lin is not None:
                    nxa_a = torch.zeros((bs, la_max, xd), dtype=torch.float32, device=device)
                    nxa_b = torch.zeros((bs, lb_max, xd), dtype=torch.float32, device=device)
                    for j, (ta, tb) in enumerate(chunk):
                        _, _, _, l1 = enc_map[ta]
                        _, _, _, l2 = enc_map[tb]
                        nxa_a[j, :l1] = torch.from_numpy(nx_map[ta]).to(device)
                        nxa_b[j, :l2] = torch.from_numpy(nx_map[tb]).to(device)
                    _, _, n_l, s_l = qnet.cross_attend_batch(nxa_a, m_a, nxa_b, m_b, use_noul_branch=True)
                cl_out.append(c_l.cpu().numpy())
                pa_out.append(p_l.cpu().numpy())
                nl_out.append(torch.softmax(n_l, dim=-1).cpu().numpy())
                sc_out.append(s_l.cpu().numpy())
        return np.concatenate(cl_out), np.concatenate(pa_out), np.concatenate(nl_out), np.concatenate(sc_out)

    # Precompute Stage-1 metrics + Stage-2 top-K cross attention for every cal episode
    rerank_k = 10
    rerank_k_pre = 12
    ep_cache = []
    cross_pairs_all = []
    ep_shortlists = []
    for ep in episodes:
        q_sv, q_tv, _, q_l = enc_map[ep["text"]]
        c_descs = [d for _, d in ep["cands"]]
        c_svs = np.stack([enc_map[d][0] for d in c_descs])
        cos384 = c_svs @ q_sv
        cos_cc = centered_cos_vec(q_sv, c_svs)
        ms_q2c = np.zeros(len(c_descs), dtype=np.float64)
        ms_c2q = np.zeros(len(c_descs), dtype=np.float64)
        for ci, d in enumerate(c_descs):
            _, c_tv, _, c_l = enc_map[d]
            sim = q_tv @ c_tv.T
            ms_q2c[ci] = float(sim.max(axis=1).mean())
            ms_c2q[ci] = float(sim.max(axis=0).mean())
        base_sim = cos_cc if cfg.use_v96_ext else cos384
        order = np.argsort(-(1.2 * base_sim + 0.35 * ms_q2c + 0.20 * ms_c2q))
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
        })

    c_logs, pa_logs, nli_ps, _ = run_cross_pairs(cross_pairs_all)
    ptr = 0
    for ep_i, ep_d in enumerate(ep_cache):
        sl = ep_shortlists[ep_i]
        tk = len(sl)
        ep_d["short_idx"] = sl[: min(rerank_k, tk)]
        ep_d["cross_map"] = {int(sl[j]): (float(c_logs[ptr + j]), float(pa_logs[ptr + j]), nli_ps[ptr + j]) for j in range(tk)}
        ptr += tk

    # Optimize `rank_weights [5]` cleanly over ID calibration accuracy
    best_wr = [1.0, 0.08, 0.056, 0.50, 0.0]
    best_id_acc = -1.0
    for w0 in (1.0, 1.4):
        for w12 in (0.0, 0.08, 0.16):
            for w3 in (0.0, 0.25, 0.50, 0.85, 1.25):
                for w4 in (0.0,):
                    cand_wr = [w0, w12, w12 * 0.7, w3, w4]
                    ok_n, tot_n = 0, 0
                    for ep_d in ep_cache:
                        if ep_d["missing"]:
                            continue
                        tot_n += 1
                        sim_a = ep_d["cos_cc"] if cfg.use_v96_ext else ep_d["cos384"]
                        fast = cand_wr[0] * sim_a + cand_wr[1] * ep_d["ms_q2c"] + cand_wr[2] * ep_d["ms_c2q"]
                        sl = ep_d["short_idx"]
                        c_vals = np.array([ep_d["cross_map"][int(i)][0] for i in sl])
                        pa_vals = np.array([ep_d["cross_map"][int(i)][1] for i in sl])
                        c_mean = float(c_vals.mean())
                        fin = fast.copy()
                        for j, ci in enumerate(sl):
                            pa_sig = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, pa_vals[j]))))
                            fin[int(ci)] += cand_wr[3] * (1.0 / (1.0 + math.exp(-(c_vals[j] - c_mean)))) + cand_wr[4] * pa_sig
                        pred_lbl = ep_d["cands"][int(np.argmax(fin))][0]
                        if pred_lbl == ep_d["gold_lbl"]:
                            ok_n += 1
                    acc = (ok_n / max(1, tot_n)) + (1e-4 * min(w3, 0.75) - 5e-5 * abs(w12 - 0.08))
                    if acc > best_id_acc:
                        best_id_acc = acc
                        best_wr = cand_wr

    # Compute exact features per episode using `best_wr` and fit 12-feature V96 gate + V95 fallback
    feats_96 = []
    feats_95 = []
    ys = []
    pair_apps = []
    cos_ccs = []
    cos_raws = []
    ms_q2cs = []
    score_temp = 0.22

    for ep_d in ep_cache:
        sim_a = ep_d["cos_cc"] if cfg.use_v96_ext else ep_d["cos384"]
        fast = best_wr[0] * sim_a + best_wr[1] * ep_d["ms_q2c"] + best_wr[2] * ep_d["ms_c2q"]
        order1 = np.argsort(-fast)
        tk = min(rerank_k, len(ep_d["cands"]))
        sl = order1[:tk]
        # Ensure we use precomputed cross_map if present or compute directly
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
            f_val = fast[int(ci)] + best_wr[3] * (1.0 / (1.0 + math.exp(-(c_vals[j] - c_mean)))) + best_wr[4] * pa_sig
            fin_sub.append((f_val, int(ci), c_vals[j], pa_vals[j], nli_list[j]))
        fin_sub.sort(key=lambda x: -x[0])

        # Rebuild full sorted array matching Rust ordering of `evals`
        fin_all = fast.copy()
        for f_val, ci, _, _, _ in fin_sub:
            fin_all[ci] = f_val
        exps = np.exp(np.clip((fin_all - fin_sub[0][0]) / score_temp, -30.0, 0.0))
        p1 = float(exps[fin_sub[0][1]] / max(1e-12, np.sum(exps)))

        t1_f, i1, t1_cl, t1_pal, t1_nli = fin_sub[0]
        k_f = float(len(ep_d["cands"]))
        pa_p1 = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t1_pal))))
        if len(fin_sub) > 1:
            t2_f, i2, t2_cl, t2_pal, _ = fin_sub[1]
            pa_p2 = 1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t2_pal))))
            m_pa = max(-0.5, min(1.0, pa_p1 - pa_p2))
            m_cc = max(0.0, float(ep_d["cos_cc"][i1] - ep_d["cos_cc"][i2]))
            m_cos = max(0.0, float(ep_d["cos384"][i1] - ep_d["cos384"][i2]))
            m_cl = max(-2.0, t1_cl - t2_cl)
            m_fin = max(-1.0, min(4.0, t1_f - t2_f))
        else:
            m_pa = pa_p1 * 0.5
            m_cc = max(0.0, float(ep_d["cos_cc"][i1]))
            m_cos = max(0.0, float(ep_d["cos384"][i1]))
            m_cl = t1_cl
            m_fin = 1.0

        k_excess = max(0.0, min(1.0, math.log(max(1e-6, p1 * k_f)) / 5.5))
        cc_mean = float(np.mean(ep_d["cos_cc"]))
        cc_std = max(0.04, float(np.std(ep_d["cos_cc"])))
        z_cc = max(-2.0, min(6.0, (float(ep_d["cos_cc"][i1]) - cc_mean) / cc_std))
        k_damped_z = z_cc * ((k_f - 1.0) / (k_f + 2.0))

        c_mean_384 = float(np.mean(ep_d["cos384"]))
        c_std_384 = max(0.02, float(np.std(ep_d["cos384"])))
        z_384 = max(-2.0, min(6.0, (float(ep_d["cos384"][i1]) - c_mean_384) / c_std_384))

        f96 = [
            float(ep_d["cos_cc"][i1]),
            float(ep_d["cos384"][i1]),
            float(ep_d["ms_q2c"][i1]),
            float(ep_d["ms_c2q"][i1]),
            pa_p1,
            1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t1_cl)))),
            k_excess,
            m_cc,
            k_damped_z,
            m_pa,
            float(np.clip(t1_nli[0] - t1_nli[2], -1.0, 1.0)),
            0.0,
        ]
        f95 = [
            float(ep_d["cos384"][i1]),
            float(ep_d["ms_q2c"][i1]),
            float(ep_d["ms_c2q"][i1]),
            1.0 / (1.0 + math.exp(-max(-20.0, min(20.0, t1_cl)))),
            p1,
            m_fin,
            m_cos,
            m_cl,
            z_384,
            0.0,
        ]
        is_right = (not ep_d["missing"]) and (ep_d["cands"][i1][0] == ep_d["gold_lbl"])
        feats_96.append(f96)
        feats_95.append(f95)
        ys.append(1.0 if (not ep_d["missing"] and is_right) else 0.0)
        pair_apps.append(pa_p1)
        cos_ccs.append(float(ep_d["cos_cc"][i1]))
        cos_raws.append(float(ep_d["cos384"][i1]))
        ms_q2cs.append(float(ep_d["ms_q2c"][i1]))

    X96 = np.array(feats_96, dtype=np.float64)
    X95 = np.array(feats_95, dtype=np.float64)
    Y = np.array(ys, dtype=np.float64)
    miss_mask = np.array([ep["missing"] for ep in episodes], dtype=bool)

    k_lens = np.array([len(ep["cands"]) for ep in episodes], dtype=np.int64)
    big_miss_mask = miss_mask & (k_lens >= 80)

    # Give missing episodes 1.8x weight and large-K (>=80) missing episodes 2.6x weight
    sw96 = np.where(big_miss_mask, 2.6, np.where(miss_mask, 1.8, np.where(Y > 0.5, 1.0, 0.90)))
    pa_arr = np.array(pair_apps)
    cc_arr = np.array(cos_ccs)
    cr_arr = np.array(cos_raws)
    mq_arr = np.array(ms_q2cs)

    w95, b95 = fit_ridge_logistic(X95, Y, reg=24.0, iters=700, sample_w=sw96)
    w95[9] = -4.0
    probs95 = 1.0 / (1.0 + np.exp(-np.clip(X95 @ w95 + b95, -30.0, 30.0)))
    best_gate95 = (0.35, 0.55, -1e9)
    for cf in (0.26, 0.32, 0.38, 0.44):
        for thr in np.linspace(0.38, 0.72, 18):
            fl_ok = (cr_arr >= cf) | (mq_arr >= cf + 0.08)
            acc = fl_ok & (probs95 >= thr)
            id_cov = float(np.mean(acc[~miss_mask] & (Y[~miss_mask] > 0.5))) if np.any(~miss_mask) else 0.0
            mfar = float(np.mean(acc[miss_mask])) if np.any(miss_mask) else 0.0
            obj = id_cov - 3.2 * max(0.0, mfar - 0.06) - 0.6 * mfar
            if obj > best_gate95[2]:
                best_gate95 = (cf, float(thr), obj)

    # Fit clean V96 K-invariant gate jointly with L2 regularization + balanced ID cohort weighting
    src_strs = [str(ep.get("src", "")) for ep in episodes]
    v96_id_mask = np.array([(not ep["missing"]) and ("v96" in s or "transfer" in s) for ep, s in zip(episodes, src_strs)], dtype=bool)
    bank_id_mask = np.array([(not ep["missing"]) and ("bank" in s) for ep, s in zip(episodes, src_strs)], dtype=bool)
    id_eval_w = np.where(v96_id_mask, 4.0, np.where(bank_id_mask, 2.0, 1.0))

    sw96_fit = np.where(big_miss_mask, 2.8, np.where(miss_mask, 2.0, np.where(v96_id_mask, 2.4, np.where(Y > 0.5, 1.2, 0.70))))
    X96_fit = X96.copy()
    X96_fit[:, 1] = 0.0  # Exclude uncentered cos384 cone bias cleanly BEFORE fitting b96
    w96, b96 = fit_ridge_logistic(X96_fit, Y, reg=42.0, iters=900, sample_w=sw96_fit)
    w96[1] = 0.0
    w96[8] = max(0.25, float(w96[8]))            # Require non-negative K-damped Z-score reward
    w96[11] = -4.0  # Strong deterministic cmd_neg_conflict guard
    probs96 = 1.0 / (1.0 + np.exp(-np.clip(X96 @ w96 + b96, -30.0, 30.0)))

    # Optimize `(min_pair_app_floor, min_cos_centered_floor, accept_threshold_v96)` matching Rust `decide_v95_choice`
    best_gate96 = (0.28, 0.16, 0.50, -1e9, 0.0, 1.0)
    fallback_gate96 = (0.34, 0.18, 0.56, -1e9, 0.0, 1.0)
    ms_v96_floor = best_gate95[0] + 0.10
    for pf in (0.16, 0.22, 0.28, 0.34, 0.42):
        for cf in (0.10, 0.16, 0.22, 0.28):
            fl_ok = (pa_arr >= pf) & ((cc_arr >= cf) | (mq_arr >= ms_v96_floor))
            for thr in np.linspace(0.24, 0.88, 33):
                acc = fl_ok & (probs96 >= thr)
                id_mask = ~miss_mask
                w_ok = float(np.sum(id_eval_w[id_mask] * (acc[id_mask] & (Y[id_mask] > 0.5))))
                w_tot = max(1e-6, float(np.sum(id_eval_w[id_mask])))
                id_cov = w_ok / w_tot if np.any(id_mask) else 0.0
                if id_cov < 0.15:
                    continue
                id_wfa = float(np.mean(acc[id_mask] & (Y[id_mask] < 0.5))) if np.any(id_mask) else 0.0
                mfar = float(np.mean(acc[miss_mask])) if np.any(miss_mask) else 0.0
                big_mfar = float(np.mean(acc[big_miss_mask])) if np.any(big_miss_mask) else mfar
                if mfar < fallback_gate96[5] - 1e-6 or (abs(mfar - fallback_gate96[5]) < 1e-6 and id_cov > fallback_gate96[4]):
                    fallback_gate96 = (pf, cf, float(thr), id_cov - 10.0 * mfar, id_cov, mfar)
                if mfar > 0.058 or big_mfar > 0.072:
                    continue
                score_obj = id_cov - 0.20 * id_wfa - 1.2 * mfar - 0.5 * big_mfar
                if score_obj > best_gate96[3]:
                    best_gate96 = (pf, cf, float(thr), score_obj, id_cov, mfar)
    if best_gate96[3] < -1e8:
        best_gate96 = fallback_gate96

    # 3. Calibrate Noul temperature & acceptance thresholds on `noul_cal` (crisp temp preserves factual recall + neutral safety)
    nc_items = cal_bundle.get("noul_cal", [])
    n_pairs = [(x["state"], x["proposition"]) for x in nc_items]
    _, _, n_probs, _ = run_cross_pairs(n_pairs)
    best_noul = (0.75, 0.44, 0.42, 0.12, -1.0, -1.0)
    lbl_idx_map = {"ENTAILMENT": 0, "NEUTRAL": 1, "CONTRADICTION": 2}
    if len(nc_items) > 0:
        logits_approx = np.log(np.clip(n_probs, 1e-6, 1.0))
        y_n = np.array([lbl_idx_map.get(x["expected_relation"], 1) for x in nc_items])
        for temp in (0.62, 0.75, 0.88):
            tp = softmax_rows(logits_approx / temp)
            for et in (0.40, 0.44, 0.48):
                for ct in (0.38, 0.42, 0.46):
                    for mg in (0.10, 0.14):
                        ok = 0
                        neu_ok = 0
                        for i, yi in enumerate(y_n):
                            pe, pn, pc = tp[i]
                            if yi == 0 and pe > pc + mg and pe >= et:
                                ok += 1
                            elif yi == 2 and pc > pe + mg and pc >= ct:
                                ok += 1
                            elif yi == 1 and not (pe >= et and pe > pc + mg) and not (pc >= ct and pc > pe + mg):
                                ok += 1
                                neu_ok += 1
                        acc = ok / len(nc_items)
                        tie_score = acc + 1e-4 * (et + ct + mg) + 5e-4 * (neu_ok / max(1, int(np.sum(y_n == 1))))
                        if tie_score > best_noul[5]:
                            best_noul = (temp, et, ct, mg, acc, tie_score)

    # 4. Calibrate Score head (`pair_weights`, `pair_temp`, `ood_weights`, conformal `q80/q90`) on `score_cal` + `cal_oos`
    sc_base = cal_bundle.get("score_cal", [])
    sc_items = list(sc_base)
    cal_miss_texts = [ep["text"] for ep in episodes if ep["missing"]]
    if cal_miss_texts and sc_base:
        seen_rbs = []
        seen_keys = set()
        for it in sc_base:
            k = tuple(it["rubric"]["levels"])
            if k not in seen_keys:
                seen_keys.add(k)
                seen_rbs.append(it["rubric"])
        for oi in range(min(24, len(cal_miss_texts))):
            sc_items.append({"text": cal_miss_texts[oi], "rubric": seen_rbs[oi % len(seen_rbs)], "gold_score": None, "abstain": True})

    sc_pairs = [(item["text"], lv) for item in sc_items for lv in item["rubric"]["levels"]]
    _, _, sc_nlis, sc_slogs = run_cross_pairs(sc_pairs)

    sc_item_feats = []
    ptr = 0
    for item in sc_items:
        txt = item["text"]
        rb = item["rubric"]
        lvls = rb["levels"]
        nl = len(lvls)
        q_sv, q_tv, _, _ = enc_map[txt]
        rows = []
        for li, lv in enumerate(lvls):
            c_sv, c_tv, _, _ = enc_map[lv]
            c384 = float(q_sv @ c_sv)
            sim = q_tv @ c_tv.T
            m1 = float(sim.max(axis=1).mean())
            m2 = float(sim.max(axis=0).mean())
            nl_p = sc_nlis[ptr + li]
            sl_val = float(sc_slogs[ptr + li])
            rows.append([c384, m1, m2, sl_val, float(nl_p[0] - nl_p[2]), float(nl_p[0])])
        ptr += nl
        sc_item_feats.append((item, np.array(rows, dtype=np.float64)))

    # Select `(slog_w, nli_w, pair_temp)` optimizing exact + negative-MAE strictly on ID `score_cal`
    best_sc_pair = ([2.4, 1.3, 0.9, 1.4, 0.7, 1.6, -1.8], 0.42, -1e9)
    for sw in (0.8, 1.3, 1.8, 2.3):
        for nw in (0.3, 0.7, 1.2):
            for pt in (0.30, 0.40, 0.52):
                pw5 = np.array([2.4, 1.3, 0.9, sw, nw], dtype=np.float64)
                ex_n, tot_n, mae_s = 0, 0, 0.0
                for item, feat_m in sc_item_feats:
                    if item["abstain"] or item.get("gold_score") is None:
                        continue
                    rb = item["rubric"]
                    nl = len(rb["levels"])
                    logits = (feat_m[:, :5] @ pw5) / pt
                    pr = np.exp(logits - logits.max())
                    pr /= pr.sum()
                    pos = np.linspace(0.0, 1.0, nl)
                    pred_pos = float(np.sum(pr * pos))
                    rng_r = max(1e-6, rb["max"] - rb["min"])
                    gn_pos = (rb["max"] - float(item["gold_score"])) / rng_r if rb["direction"] == "descending" else (float(item["gold_score"]) - rb["min"]) / rng_r
                    tot_n += 1
                    mae_s += abs(pred_pos - gn_pos)
                    if abs(pred_pos - gn_pos) < 0.5 / max(1, nl - 1):
                        ex_n += 1
                obj = (ex_n / max(1, tot_n)) - 1.25 * (mae_s / max(1, tot_n))
                if obj > best_sc_pair[2]:
                    best_sc_pair = ([2.4, 1.3, 0.9, sw, nw, 1.6, -1.8], pt, obj)

    pair_w = best_sc_pair[0]
    pair_temp = float(best_sc_pair[1])
    pw5_opt = np.array(pair_w[:5], dtype=np.float64)

    sc_ood_feats, sc_ood_y, sc_max_cos, resids = [], [], [], []
    for item, feat_m in sc_item_feats:
        rb = item["rubric"]
        nl = len(rb["levels"])
        logits = (feat_m[:, :5] @ pw5_opt) / pair_temp
        pr = np.exp(logits - logits.max())
        pr /= pr.sum()
        ord_p = np.sort(pr)[::-1]
        m_cos = float(feat_m[:, 0].max())
        m_ms = float(np.maximum(feat_m[:, 1], feat_m[:, 2]).max())
        m_ent = float(feat_m[:, 5].max())
        sc_ood_feats.append([m_cos, m_ms, m_ent, float(ord_p[0]), float(ord_p[0] - (ord_p[1] if len(ord_p) > 1 else 0.0)), 0.0])
        sc_ood_y.append(0.0 if item["abstain"] else 1.0)
        sc_max_cos.append(m_cos)
        if not item["abstain"] and item.get("gold_score") is not None:
            pos = np.linspace(0.0, 1.0, nl)
            pred_pos = float(np.sum(pr * pos))
            rng_r = max(1e-6, rb["max"] - rb["min"])
            gn_pos = (rb["max"] - float(item["gold_score"])) / rng_r if rb["direction"] == "descending" else (float(item["gold_score"]) - rb["min"]) / rng_r
            resids.append(abs(pred_pos - gn_pos))

    Xo = np.array(sc_ood_feats, dtype=np.float64) if sc_ood_feats else np.zeros((1, 6))
    Yo = np.array(sc_ood_y, dtype=np.float64) if sc_ood_y else np.ones(1)
    best_sc_floor, best_sc_thr = 0.28, 0.52
    if np.any(Yo == 0) and np.any(Yo == 1):
        sw_sc = np.where(Yo < 0.5, 1.6, 1.0)
        ood_w, ood_b = fit_ridge_logistic(Xo, Yo, reg=1.5, iters=700, sample_w=sw_sc)
        p_sc = 1.0 / (1.0 + np.exp(-np.clip(Xo @ ood_w + ood_b, -30.0, 30.0)))
        cos_sc = np.array(sc_max_cos, dtype=np.float64)
        in_m, ood_m = Yo > 0.5, Yo <= 0.5
        best_sc_obj = -1e9
        for sfl in (0.26, 0.30, 0.34, 0.38):
            fl_m = cos_sc >= sfl
            for sthr in np.linspace(0.46, 0.70, 13):
                acc_m = fl_m & (p_sc >= sthr)
                in_r = float(np.mean(acc_m[in_m]))
                ood_f = float(np.mean(acc_m[ood_m]))
                obj = in_r - 0.9 * ood_f - 4.0 * max(0.0, ood_f - 0.08)
                if obj > best_sc_obj:
                    best_sc_obj = obj
                    best_sc_floor, best_sc_thr = sfl, float(sthr)
    else:
        ood_w, ood_b = np.array([2.5, 1.2, 0.8, 0.6, 0.4, 1.0]), -1.4

    q80 = float(np.quantile(resids, 0.80)) if len(resids) >= 5 else 0.24
    q90 = float(np.quantile(resids, 0.90)) if len(resids) >= 5 else 0.32

    return {
        "sent_mean": [float(v) for v in sent_mean],
        "choice_gate": {
            "rank_weights": [float(x) for x in best_wr],
            "accept_weights": [float(x) for x in w95],
            "accept_bias": float(b95),
            "platt_a": 1.0,
            "platt_b": 0.0,
            "accept_threshold": float(best_gate95[1]),
            "min_cos_floor": float(best_gate95[0]),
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
            "accept_threshold_v96": float(best_gate96[2]),
            "min_pair_app_floor": float(best_gate96[0]),
            "min_cos_centered_floor": float(best_gate96[1]),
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
            "conformal_q80_norm": max(0.15, min(0.34, q80)),
            "conformal_q90_norm": max(0.20, min(0.42, q90)),
        },
        "cal_summary": {
            "cal_id_acc": best_id_acc,
            "cal_v96_id_cov": best_gate96[4],
            "cal_v96_mfar": best_gate96[5],
            "cal_noul_acc": best_noul[4],
            "cal_score_q80": q80,
            "cal_score_pair_temp": pair_temp,
        },
    }


def export_model_alrsr1(qnet: AlrV96Net, tok: UnigramViterbiFast, cfg: RunConfig, cal_res: dict, out_path: Path, train_pairs: int = 17891) -> tuple[int, dict]:
    """Serialize quantized `AlrV96Net` + calibration cleanly into pure-Rust `.alrsr1`."""
    subword_q, subword_scales = quantize_i8_per_row(qnet.emb.weight.detach().cpu().float().numpy())
    d = cfg.dim

    # Pack layers matching `GruLayerWeightsV95`
    layers_json = []
    for layer in qnet.layers:
        g = layer.gru
        layers_json.append({
            "hidden_dir": layer.hidden_dir,
            "ff_dim": layer.ff_dim,
            "w_ih_f": qmat_dict(g.weight_ih_l0.detach().cpu().numpy()),
            "b_ih_f": [float(v) for v in g.bias_ih_l0.detach().cpu().numpy()],
            "w_hh_f": qmat_dict(g.weight_hh_l0.detach().cpu().numpy()),
            "b_hh_f": [float(v) for v in g.bias_hh_l0.detach().cpu().numpy()],
            "w_ih_b": qmat_dict(g.weight_ih_l0_reverse.detach().cpu().numpy()),
            "b_ih_b": [float(v) for v in g.bias_ih_l0_reverse.detach().cpu().numpy()],
            "w_hh_b": qmat_dict(g.weight_hh_l0_reverse.detach().cpu().numpy()),
            "b_hh_b": [float(v) for v in g.bias_hh_l0_reverse.detach().cpu().numpy()],
            "proj_o": qmat_dict(layer.proj_o.weight.detach().cpu().numpy()),
            "proj_o_b": [float(v) for v in layer.proj_o.bias.detach().cpu().numpy()],
            "ln_gru_g": [float(v) for v in layer.ln_gru.weight.detach().cpu().numpy()],
            "ln_gru_b": [float(v) for v in layer.ln_gru.bias.detach().cpu().numpy()],
            "ff_w1": qmat_dict(layer.ff1.weight.detach().cpu().numpy()),
            "ff_b1": [float(v) for v in layer.ff1.bias.detach().cpu().numpy()],
            "ff_w2": qmat_dict(layer.ff2.weight.detach().cpu().numpy()),
            "ff_b2": [float(v) for v in layer.ff2.bias.detach().cpu().numpy()],
            "ln_ff_g": [float(v) for v in layer.ln_ff.weight.detach().cpu().numpy()],
            "ln_ff_b": [float(v) for v in layer.ln_ff.bias.detach().cpu().numpy()],
        })

    cw = qnet.conv.weight.detach().cpu().numpy()[:, 0, :]  # [d, 3]
    conv_flat = np.concatenate([cw[:, 0], cw[:, 1], cw[:, 2]]).astype(np.float32)

    v95_spec = {
        "schema": 1,
        "model_tag": cfg.name,
        "dim": d,
        "tok_dim": cfg.tok_dim,
        "cross_dim": cfg.cross_dim,
        "esim_hidden": cfg.esim_hidden,
        "cross_hidden": cfg.cross_hidden,
        "max_seq_len": MAX_SEQ_LEN,
        "unk_id": tok.unk_id,
        "sp_pieces": tok.pieces[: cfg.vocab_size],
        "sp_scores": tok.scores[: cfg.vocab_size],
        "pos_emb": qmat_dict(qnet.pos_emb.weight.detach().cpu().numpy()),
        "emb_scale": float(qnet.emb_scale.detach().cpu().item()),
        "ln0_g": [float(v) for v in qnet.ln0.weight.detach().cpu().numpy()],
        "ln0_b": [float(v) for v in qnet.ln0.bias.detach().cpu().numpy()],
        "conv_w": [float(v) for v in conv_flat],
        "conv_b": [float(v) for v in qnet.conv.bias.detach().cpu().numpy()],
        "ln1_g": [float(v) for v in qnet.ln1.weight.detach().cpu().numpy()],
        "ln1_b": [float(v) for v in qnet.ln1.bias.detach().cpu().numpy()],
        "layers": layers_json,
        "attn_pool_w": [float(v) for v in qnet.attn_pool.weight.detach().cpu().numpy().ravel()],
        "attn_pool_b": float(qnet.attn_pool.bias.detach().cpu().item()),
        "cls_mix": float(qnet.cls_mix.detach().cpu().item()),
        "sent_proj": qmat_dict(qnet.sent_proj.weight.detach().cpu().numpy()),
        "sent_bias": [float(v) for v in qnet.sent_proj.bias.detach().cpu().numpy()],
        "tok_proj": qmat_dict(qnet.tok_proj.weight.detach().cpu().numpy()),
        "tok_bias": [float(v) for v in qnet.tok_proj.bias.detach().cpu().numpy()],
        "xa_proj": qmat_dict(qnet.xa_proj.weight.detach().cpu().numpy()),
        "xa_bias": [float(v) for v in qnet.xa_proj.bias.detach().cpu().numpy()],
        "esim_w": qmat_dict(qnet.esim_lin.weight.detach().cpu().numpy()),
        "esim_b": [float(v) for v in qnet.esim_lin.bias.detach().cpu().numpy()],
        "cross_hidden_w": qmat_dict(qnet.cross_hidden_lin.weight.detach().cpu().numpy()),
        "cross_hidden_b": [float(v) for v in qnet.cross_hidden_lin.bias.detach().cpu().numpy()],
        "w_cross_choice": [float(v) for v in qnet.head_choice.weight.detach().cpu().numpy().ravel()],
        "b_cross_choice": float(qnet.head_choice.bias.detach().cpu().item()),
        "w_nli": [
            [float(v) for v in qnet.head_nli.weight.detach().cpu().numpy()[c]]
            for c in range(3)
        ],
        "b_nli": [float(v) for v in qnet.head_nli.bias.detach().cpu().numpy()],
        "w_cross_score": [float(v) for v in qnet.head_score.weight.detach().cpu().numpy().ravel()],
        "b_cross_score": float(qnet.head_score.bias.detach().cpu().item()),
        "choice_gate": cal_res["choice_gate"],
        "noul_cal": cal_res["noul_cal"],
        "score_head": cal_res["score_head"],
    }
    if cfg.use_v96_ext:
        v96_dict = dict(cal_res["v96_gate"])
        if qnet.noul_xa_proj is not None and qnet.noul_esim_lin is not None and qnet.noul_cross_hidden_lin is not None:
            v96_dict["noul_cross"] = {
                "xa_proj": qmat_dict(qnet.noul_xa_proj.weight.detach().cpu().numpy()),
                "xa_bias": [float(v) for v in qnet.noul_xa_proj.bias.detach().cpu().numpy()],
                "esim_w": qmat_dict(qnet.noul_esim_lin.weight.detach().cpu().numpy()),
                "esim_b": [float(v) for v in qnet.noul_esim_lin.bias.detach().cpu().numpy()],
                "cross_hidden_w": qmat_dict(qnet.noul_cross_hidden_lin.weight.detach().cpu().numpy()),
                "cross_hidden_b": [float(v) for v in qnet.noul_cross_hidden_lin.bias.detach().cpu().numpy()],
            }
        v95_spec["v96"] = v96_dict

    outer_spec = {
        "flavor": "distilled_contextual_v91",
        "dim": d,
        "vocab": [],
        "vocab_idf": [],
        "vocab_scales": [],
        "subword_buckets": cfg.vocab_size,
        "subword_scales": [float(s) for s in subword_scales],
        "mean_center": [0.0] * d,
        "proj_q": [],
        "proj_q_bias": [],
        "proj_c": [],
        "proj_c_bias": [],
        "hadamard_weights": [],
        "head_weights": [0.0] * 24,
        "head_bias": 0.0,
        "logit_temp": 1.0,
        "calibration": {
            "accept_prob": 0.5,
            "min_margin": 0.02,
            "min_raw_support": 0.14,
            "platt_a": 1.0,
            "platt_b": 0.0,
            "w_margin": 0.28,
            "w_zscore": 0.12,
            "w_support": 0.45,
            "cal_ece": 0.05,
            "cal_brier": 0.10,
            "target_oos_far": 0.05,
            "calibration_digest": hashlib.sha256(cfg.name.encode()).hexdigest()[:16],
        },
        "provenance": {
            "trained_on": "v9_6_multilingual_transfer_clean",
            "teacher_id": "e5-small+mdeberta-mnli+minilmv2",
            "seed": cfg.seed,
            "epochs": cfg.steps,
            "train_pairs": train_pairs,
            "vocab_size": 0,
            "subword_buckets": cfg.vocab_size,
            "dim": d,
            "train_ms": 0.0,
        },
        "repr_version": REPR_VERSION_V9_6 if cfg.use_v96_ext else REPR_VERSION_V9_5,
        "v95": v95_spec,
    }
    file_bytes = write_alrsr1_file(outer_spec, subword_q, out_path)
    return file_bytes, cal_res["cal_summary"]


class V96DataIndex:
    """Fast GPU/CPU tensorized data index built once per vocabulary size."""

    def __init__(self, bundle: dict, e5_embs: np.ndarray, tok: UnigramViterbiFast, device: torch.device, n_orig: int = 17891):
        self.t2i: dict[str, int] = bundle["text_to_idx"]
        texts = [""] * len(self.t2i)
        for t, idx in self.t2i.items():
            texts[idx] = t
        self.texts = texts
        self.n_orig = min(n_orig, len(texts))
        ids_mat = np.zeros((len(texts), MAX_SEQ_LEN), dtype=np.int64)
        lens_arr = np.zeros(len(texts), dtype=np.int64)
        for idx, t in enumerate(texts):
            p, l = tok.encode_wrapped(t, MAX_SEQ_LEN)
            ids_mat[idx] = p
            lens_arr[idx] = l
        self.ids = torch.from_numpy(ids_mat).to(device)
        self.lens_cpu = torch.from_numpy(lens_arr)
        self.lens = self.lens_cpu.to(device)
        self.e5 = torch.from_numpy(e5_embs.astype(np.float32)).to(device)
        self.e5_raw_mean = self.e5[: self.n_orig].mean(dim=0, keepdim=True)
        self.e5_cent_norm = F.normalize(self.e5 - self.e5_raw_mean, dim=-1, eps=1e-6)

        v_sz = len(tok.pieces)
        self.word_piece_idx = np.array(
            [i for i in range(4, v_sz) if tok.pieces[i].startswith("▁") and len(tok.pieces[i]) >= 4],
            dtype=np.int64,
        )
        p_ids = torch.zeros((v_sz, MAX_SEQ_LEN), dtype=torch.long, device=device)
        p_ids[:, 0] = 0
        p_ids[:, 1] = torch.arange(v_sz, device=device)
        p_ids[:, 2] = 2
        self.piece_ids = p_ids
        self.piece_lens_cpu = torch.full((v_sz,), 3, dtype=torch.long)

        # Diverse index excluding clinc150_tr & banking77_tr for clean Stage-2 E5 relational distillation
        cb_set = set()
        for pn in ("clinc150_tr", "banking77_tr"):
            if pn in bundle["choice_pools"]:
                cb_set.update(q["text"] for q in bundle["choice_pools"][pn]["queries"])
        self.diverse_idx = np.array(
            [i for i, t in enumerate(texts) if t not in cb_set], dtype=np.int64
        )

        # Index pools cleanly
        self.pools = []
        self.pool_weights = []
        for pname, p in bundle["choice_pools"].items():
            cands = p["candidates"]
            prim_idx = [self.t2i[c["primary"]] for c in cands]
            para_idx = [self.t2i.get(c.get("paraphrase") or c["primary"], self.t2i[c["primary"]]) for c in cands]
            lbl2ci = {c["label"]: i for i, c in enumerate(cands)}
            q_pairs = []
            for q in p["queries"]:
                qi = self.t2i.get(q["text"])
                ci = lbl2ci.get(q["label"])
                if qi is not None and ci is not None:
                    q_pairs.append((qi, ci))
            if not q_pairs or len(prim_idx) < 2:
                continue
            self.pools.append({
                "name": pname,
                "prim_idx": torch.tensor(prim_idx, dtype=torch.long, device=device),
                "prim_idx_cpu": torch.tensor(prim_idx, dtype=torch.long),
                "para_idx": torch.tensor(para_idx, dtype=torch.long, device=device),
                "para_idx_cpu": torch.tensor(para_idx, dtype=torch.long),
                "q_idx": np.array([x[0] for x in q_pairs], dtype=np.int64),
                "g_idx": np.array([x[1] for x in q_pairs], dtype=np.int64),
            })
            # Stratified balancing so CLINC150 (90 intents) never collapses under Banking77
            if pname == "clinc150_tr":
                w = 24.0
            elif pname == "banking77_tr":
                w = 14.0
            elif pname.startswith("v96_"):
                w = 6.0 if "comp" in pname else 4.5
            elif pname.startswith("v95_") or pname.startswith("v91_") or pname.startswith("v93_"):
                w = 3.0
            else:
                w = 0.25  # many small kit_jev pools aggregate ~8-10 weight total
            self.pool_weights.append(w)

        self.pool_probs = np.array(self.pool_weights, dtype=np.float64)
        self.pool_probs /= self.pool_probs.sum()

        # Global cross-domain Choice meta-pool (prevents narrow single-domain candidate overfitting)
        meta_prim, meta_para, meta_q_pairs = [], [], []
        seen_meta = set()
        for pool in self.pools:
            lbl_to_m: dict[int, int] = {}
            prims = pool["prim_idx_cpu"].tolist()
            paras = pool["para_idx_cpu"].tolist()
            for li, ti in enumerate(prims):
                txt = self.texts[ti]
                if txt not in seen_meta:
                    seen_meta.add(txt)
                    lbl_to_m[li] = len(meta_prim)
                    meta_prim.append(ti)
                    meta_para.append(paras[li])
            for qi, gi in zip(pool["q_idx"], pool["g_idx"]):
                if int(gi) in lbl_to_m:
                    meta_q_pairs.append((int(qi), lbl_to_m[int(gi)]))
        self.meta_prim_np = np.array(meta_prim, dtype=np.int64)
        self.meta_para_np = np.array(meta_para, dtype=np.int64)
        self.meta_q_arr = np.array([x[0] for x in meta_q_pairs], dtype=np.int64)
        self.meta_g_arr = np.array([x[1] for x in meta_q_pairs], dtype=np.int64)

        # Index bi_pairs
        self.bi_a = np.array([self.t2i[x["a"]] for x in bundle["bi_pairs"] if x["a"] in self.t2i and x["b"] in self.t2i], dtype=np.int64)
        self.bi_b = np.array([self.t2i[x["b"]] for x in bundle["bi_pairs"] if x["a"] in self.t2i and x["b"] in self.t2i], dtype=np.int64)

        # Index pair_app_examples stratified cleanly (`32 pos` vs `32 neg`: zero structured-only shift)
        self.pa_pos_hi = []
        self.pa_pos = []
        self.pa_neg_hard = []
        self.pa_neg_ood = []
        for ex in bundle["pair_app_examples"]:
            qi = self.t2i.get(ex["q"])
            ci = self.t2i.get(ex["c"])
            if qi is None or ci is None:
                continue
            kind = ex["kind"]
            if ex["label"] > 0.5:
                self.pa_pos.append((qi, ci))
                if kind.startswith("comp_") or kind.startswith("v96_") or kind.startswith("v95_") or kind.startswith("v93_"):
                    self.pa_pos_hi.append((qi, ci))
            elif kind.startswith("comp_wrong_"):
                for _ in range(4):
                    self.pa_neg_hard.append((qi, ci))
            elif "ood" in kind or "clinc_oos" in kind or "wrong_" in kind or "missing" in kind:
                self.pa_neg_ood.append((qi, ci))
            else:
                self.pa_neg_hard.append((qi, ci))
        if not self.pa_pos_hi:
            self.pa_pos_hi = list(self.pa_pos)
        self.pa_pos_hi = np.array(self.pa_pos_hi, dtype=np.int64)
        self.pa_pos = np.array(self.pa_pos, dtype=np.int64)
        self.pa_neg_hard = np.array(self.pa_neg_hard, dtype=np.int64)
        self.pa_neg_ood = np.array(self.pa_neg_ood, dtype=np.int64)

        # Index Noul stratified by quality + language (`en_decl`, `pt_decl`, `hi_comp`) across ENT/NEU/CON
        lbl_map = {"ENTAILMENT": 0, "NEUTRAL": 1, "CONTRADICTION": 2}
        hi_buckets = [[], [], []]
        std_buckets = [[], [], []]
        en_buckets = [[], [], []]
        pt_buckets = [[], [], []]
        for nt in bundle["noul_train"]:
            si = self.t2i.get(nt["state"])
            pi = self.t2i.get(nt["proposition"])
            if si is None or pi is None:
                continue
            g = lbl_map.get(nt.get("gold_relation", "NEUTRAL"), 1)
            oh = np.zeros(3, dtype=np.float32)
            oh[g] = 1.0
            md = np.array(nt.get("md_probs", oh), dtype=np.float32)
            ml = np.array(nt.get("ml_probs", oh), dtype=np.float32)
            ens = 0.5 * md + 0.5 * ml
            src_tag = str(nt.get("source", ""))
            lg = str(nt.get("language", "en"))
            is_hi = (
                src_tag.startswith("v96")
                or src_tag.startswith("paraphrase")
                or src_tag.startswith("compositional")
                or src_tag == "v93_tr"
                or src_tag.startswith("v95")
                or src_tag.startswith("v91")
            )
            w_gold = 0.94 if is_hi else (0.76 if "assin2" in src_tag else 0.88)
            soft = w_gold * oh + (1.0 - w_gold) * ens
            soft /= max(1e-8, float(soft.sum()))
            target_b = hi_buckets if is_hi else std_buckets
            reps = 3 if (src_tag.startswith("paraphrase") or src_tag.startswith("compositional") or src_tag == "v93_tr" or src_tag == "v96_dec_flip_con") else 1
            for _ in range(reps):
                target_b[g].append((si, pi, soft))
            if lg == "en":
                en_buckets[g].append((si, pi, soft))
            elif lg == "pt-BR":
                pt_buckets[g].append((si, pi, soft))

        # Enrich cross-lingual paraphrase ENTAILMENT from symmetric `bi_pairs` + low-sim NEUTRAL distractors
        soft_ent = np.array([0.96, 0.03, 0.01], dtype=np.float32)
        soft_neu = np.array([0.02, 0.96, 0.02], dtype=np.float32)
        bi_valid = [x for x in bundle["bi_pairs"] if x["a"] in self.t2i and x["b"] in self.t2i and x.get("source") != "v96_desc_pos"]
        bi_stride = max(1, len(bi_valid) // 180)
        for x in bi_valid[::bi_stride]:
            ai, bi_v = self.t2i[x["a"]], self.t2i[x["b"]]
            hi_buckets[0].append((ai, bi_v, soft_ent))
            hi_buckets[0].append((bi_v, ai, soft_ent))
        rng_n = np.random.default_rng(9607)
        for _ in range(280):
            i1 = int(rng_n.integers(0, len(self.bi_a)))
            i2 = int(rng_n.integers(0, len(self.bi_b)))
            a_i, b_j = int(self.bi_a[i1]), int(self.bi_b[i2])
            if float(e5_embs[a_i] @ e5_embs[b_j]) < 0.36:
                hi_buckets[1].append((a_i, b_j, soft_neu))

        for cls_i in range(3):
            if not hi_buckets[cls_i]:
                hi_buckets[cls_i] = std_buckets[cls_i]
            if not std_buckets[cls_i]:
                std_buckets[cls_i] = hi_buckets[cls_i]
            if not en_buckets[cls_i]:
                en_buckets[cls_i] = hi_buckets[cls_i]
            if not pt_buckets[cls_i]:
                pt_buckets[cls_i] = std_buckets[cls_i]

        def pack_bucket(b):
            return (np.array([x[0] for x in b], dtype=np.int64), np.array([x[1] for x in b], dtype=np.int64), np.stack([x[2] for x in b]))

        self.noul_hi_buckets = [pack_bucket(b) for b in hi_buckets]
        self.noul_std_buckets = [pack_bucket(b) for b in std_buckets]
        self.noul_en_buckets = [pack_bucket(b) for b in en_buckets]
        self.noul_pt_buckets = [pack_bucket(b) for b in pt_buckets]

        # Score groups + STS pairs
        self.score_groups = []
        for sc in bundle["score_train"]:
            if sc.get("abstain"):
                continue
            qi = self.t2i.get(sc["text"])
            lvs = [self.t2i.get(lv) for lv in sc["levels"]]
            if qi is not None and all(x is not None for x in lvs):
                self.score_groups.append((qi, np.array(lvs, dtype=np.int64), int(sc["gold_level"]), float(sc["norm_score"])))

        sts_rows = [
            x for x in bundle["assin_sts_train"]
            if x["premise"] in self.t2i and x["hypothesis"] in self.t2i
        ]
        self.sts_a = np.array([self.t2i[x["premise"]] for x in sts_rows], dtype=np.int64)
        self.sts_b = np.array([self.t2i[x["hypothesis"]] for x in sts_rows], dtype=np.int64)
        self.sts_y = torch.tensor(
            [float(x.get("sim_norm", x.get("norm_score", 0.5))) for x in sts_rows],
            dtype=torch.float32,
            device=device,
        )


def train_and_export_single(
    cfg: RunConfig,
    data_idx: V96DataIndex,
    e5_subword_init: np.ndarray,
    tok: UnigramViterbiFast,
    cal_bundle: dict,
    device: torch.device,
    use_bf16: bool,
    out_path: Path,
    e5_l12_pieces: np.ndarray | None = None,
) -> dict:
    random.seed(cfg.seed)
    np.random.seed(cfg.seed)
    torch.manual_seed(cfg.seed)
    if device.type == "cuda":
        torch.cuda.manual_seed_all(cfg.seed)
        torch.cuda.reset_peak_memory_stats(device)

    rng = np.random.default_rng(cfg.seed)
    net = AlrV96Net(cfg, e5_subword_init).to(device)
    emb_params = [p for n, p in net.named_parameters() if n.startswith("emb.") or n == "pos_emb.weight"]
    other_params = [p for n, p in net.named_parameters() if not (n.startswith("emb.") or n == "pos_emb.weight")]
    stage2_steps = min(600, max(160, int(cfg.steps * 0.28))) if cfg.two_stage else 0
    stage1_steps = max(1, cfg.steps - stage2_steps)
    opt = torch.optim.AdamW(
        [
            {"params": emb_params, "lr": cfg.lr * 1.25, "weight_decay": 1e-4},
            {"params": other_params, "lr": cfg.lr * 0.96, "weight_decay": 1e-3},
        ]
    )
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
    total_texts = len(data_idx.texts)
    n_orig = data_idx.n_orig
    last_losses = {}
    backbone_frozen = False

    net.train()
    for step in range(cfg.steps):
        if cfg.two_stage and step == stage1_steps and not backbone_frozen:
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

        # 1. E5 alignment + word-piece contextual anchoring (Stage 1)
        e5_b_cpu = None
        wp_sel_cpu = None
        run_heads = (not cfg.two_stage) or backbone_frozen
        if not backbone_frozen:
            if total_texts > n_orig:
                e5_orig_p = rng.integers(0, n_orig, size=168)
                e5_ext_p = rng.integers(n_orig, total_texts, size=24)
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

        # 2. Choice + global meta-pool mixing + bi_pairs + balanced 32:32 pair_app
        choice_pool = None
        c_cpu = None
        q_b_cpu = None
        div_a_np = None
        div_b_np = None
        if cfg.enable_choice:
            use_meta = cfg.balance_clinc and len(data_idx.meta_q_arr) > 0 and ((step % 2 == 0) if backbone_frozen else (step % 3 == 2))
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
                use_para = (step % 4 == 2)
                src_m = data_idx.meta_para_np if use_para else data_idx.meta_prim_np
                c_cpu = torch.from_numpy(src_m[np.array(uniq_m, dtype=np.int64)])
                push_idx("cand", c_cpu)
                choice_pool = {"name": "meta_pool"}
            else:
                if not cfg.balance_clinc:
                    p_sel = (
                        next((p for p in data_idx.pools if p["name"] == "banking77_tr"), data_idx.pools[0])
                        if rng.random() < 0.50
                        else data_idx.pools[int(rng.choice(len(data_idx.pools), p=data_idx.pool_probs))]
                    )
                else:
                    p_sel = data_idx.pools[int(rng.choice(len(data_idx.pools), p=data_idx.pool_probs))]
                choice_pool = p_sel
                q_pick = rng.integers(0, len(p_sel["q_idx"]), size=32)
                q_b_cpu = torch.from_numpy(p_sel["q_idx"][q_pick])
                push_idx("cq", q_b_cpu)
                cg_idx = torch.from_numpy(p_sel["g_idx"][q_pick]).to(device)
                use_para = (step % 3 == 1)
                c_cpu = p_sel["para_idx_cpu"] if use_para else p_sel["prim_idx_cpu"]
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
                # Balance live ID query->gold_cand pairs against hard structural traps + cross-pool missing (`32 pos : 32 neg`)
                pa_pos_h = rng.integers(0, len(data_idx.pa_pos_hi), size=10)
                pa_pos_s = rng.integers(0, len(data_idx.pa_pos), size=10)
                live_pos_q = q_b_cpu[:12].numpy()
                live_pos_c = c_cpu[cg_idx[:12].cpu()].numpy()
                live_pos = np.stack([live_pos_q, live_pos_c], axis=1)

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

                pa_pairs = np.concatenate(
                    [data_idx.pa_pos_hi[pa_pos_h], data_idx.pa_pos[pa_pos_s], live_pos,
                     data_idx.pa_neg_hard[pa_hard_p], data_idx.pa_neg_ood[pa_ood_p], live_miss],
                    axis=0,
                )
                push_idx("paq", torch.from_numpy(pa_pairs[:, 0]))
                push_idx("pac", torch.from_numpy(pa_pairs[:, 1]))
                pa_targets = torch.tensor([0.96] * 32 + [0.02] * 32, dtype=torch.float32, device=device)

        # 3. Language- + Class-balanced Noul (Stage 2 or single-stage only, zero interference with Stage-1 Choice backbone)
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

        # 4. Score + STS (Stage 2 or single-stage only)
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

            l_choice_v = torch.tensor(0.0, device=device)
            l_pa_v = torch.tensor(0.0, device=device)
            drop_stage = 0.10 if backbone_frozen else 0.06
            if cfg.enable_choice and choice_pool is not None:
                q_sv, q_tv, q_xv, q_mk = take("cq")
                c_sv, c_tv, c_xv, c_mk = take("cand")
                q_sv_c = F.normalize(q_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)
                c_sv_c = F.normalize(c_sv - data_idx.e5_raw_mean, dim=-1, eps=1e-6)

                k_hard_n = min(11, c_sv.shape[0] - 1) if backbone_frozen else min(7, c_sv.shape[0] - 1)
                with torch.no_grad():
                    neg_scores = (q_sv_c @ c_sv_c.t()).clone()
                    neg_scores[torch.arange(len(cg_idx), device=device), cg_idx] = -99.0
                    hard_cols = torch.topk(neg_scores, k=k_hard_n, dim=-1).indices
                    cand_sub = torch.cat([cg_idx.unsqueeze(1), hard_cols], dim=1)
                b_c, kh = cand_sub.shape
                sub_q_tv = q_tv.unsqueeze(1).expand(-1, kh, -1, -1).reshape(b_c * kh, MAX_SEQ_LEN, -1)
                sub_q_mk = q_mk.unsqueeze(1).expand(-1, kh, -1).reshape(b_c * kh, MAX_SEQ_LEN)
                sub_c_tv = c_tv[cand_sub.reshape(-1)]
                sub_c_mk = c_mk[cand_sub.reshape(-1)]
                mq2c, mc2q = maxsim_matrix(sub_q_tv, sub_q_mk, sub_c_tv, sub_c_mk)
                ms_logits = ((mq2c + mc2q) * 0.5).view(b_c, kh) * 14.0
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
                    l_choice_v = 1.00 * l_ce_cos + 0.45 * l_ce_ms + 0.90 * l_bi
                    if not cfg.two_stage:
                        sub_q_xv = q_xv.unsqueeze(1).expand(-1, kh, -1, -1).reshape(b_c * kh, MAX_SEQ_LEN, -1)
                        sub_c_xv = c_xv[cand_sub.reshape(-1)]
                        ch_log, _, _, _ = net.cross_attend_batch(sub_q_xv, sub_q_mk, sub_c_xv, sub_c_mk, hc_drop=drop_stage, use_noul_branch=False)
                        l_choice_v = l_choice_v + 0.40 * F.cross_entropy(ch_log.view(b_c, kh), torch.zeros(b_c, dtype=torch.long, device=device))
                else:
                    sub_q_xv = q_xv.unsqueeze(1).expand(-1, kh, -1, -1).reshape(b_c * kh, MAX_SEQ_LEN, -1)
                    sub_c_xv = c_xv[cand_sub.reshape(-1)]
                    ch_log, _, _, _ = net.cross_attend_batch(sub_q_xv, sub_q_mk, sub_c_xv, sub_c_mk, hc_drop=drop_stage, use_noul_branch=False)
                    ch_mat = ch_log.view(b_c, kh)
                    l_ce_cross = F.cross_entropy(ch_mat, torch.zeros(b_c, dtype=torch.long, device=device))
                    with torch.no_grad():
                        e5_sub = (data_idx.e5_cent_norm[q_b_cpu.to(device)].unsqueeze(1) * data_idx.e5_cent_norm[c_cpu.to(device)][cand_sub]).sum(dim=-1)
                    l_esim_e5_hard = F.kl_div(F.log_softmax(ch_mat, dim=-1), F.softmax(e5_sub / 0.04, dim=-1), reduction="batchmean")
                    l_choice_v = 0.55 * l_ce_cross + 0.85 * l_esim_e5_hard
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
                        ch_p, _, _, _ = net.cross_attend_batch(da_xv[ri], da_mk[ri], db_xv[ci], db_mk[ci], hc_drop=drop_stage, use_noul_branch=False)
                        l_esim_e5 = F.kl_div(F.log_softmax(ch_p.view(24, 4), dim=-1), F.softmax(t_tgt.view(24, 4) * 8.0, dim=-1), reduction="batchmean")
                        l_choice_v = l_choice_v + 0.45 * l_esim_e5
                loss = loss + cfg.w_choice * l_choice_v

                if run_heads:
                    _, _, pax_q, pam_q = take("paq")
                    _, _, pax_c, pam_c = take("pac")
                    _, pa_logits, _, _ = net.cross_attend_batch(
                        pax_q, pam_q, pax_c, pam_c, hc_drop=drop_stage, use_noul_branch=False, detach_pair_app=False
                    )
                    l_pa_v = F.binary_cross_entropy_with_logits(pa_logits, pa_targets)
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
                _, _, _, st_log = net.cross_attend_batch(sa_xv, sa_mk, sb_xv, sb_mk, hc_drop=drop_stage, use_noul_branch=True)
                s_cos = ((sa_sv * sb_sv).sum(dim=-1) + 0.1).clamp(0.0, 1.0)
                st_sig = torch.sigmoid(st_log)
                l_sts = F.smooth_l1_loss(0.65 * st_sig + 0.35 * s_cos, sy_tgt)
                st_diff_t = (sy_tgt.unsqueeze(1) - sy_tgt.unsqueeze(0))
                st_diff_p = (st_sig.unsqueeze(1) - st_sig.unsqueeze(0))
                pair_m = st_diff_t > 0.25
                l_sts_rank = F.relu(0.15 - st_diff_p)[pair_m].mean() if torch.any(pair_m) else torch.tensor(0.0, device=device)

                gq_sv, gq_tv, gq_xv, gq_mk = take_noul("gq")
                gl_sv, gl_tv, gl_xv, gl_mk = take_noul("gl")
                mq2l, ml2q = maxsim_matrix(gq_tv, gq_mk, gl_tv, gl_mk)
                _, _, g_nli, g_slog = net.cross_attend_batch(gq_xv, gq_mk, gl_xv, gl_mk, hc_drop=drop_stage, use_noul_branch=True)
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
                score_scale = cfg.w_score if backbone_frozen or not cfg.two_stage else 0.65 * cfg.w_score
                loss = loss + score_scale * l_score_v

        if not torch.isfinite(loss):
            nan_count += 1
            opt.zero_grad(set_to_none=True)
            continue

        loss.backward()
        torch.nn.utils.clip_grad_norm_([p for p in net.parameters() if p.requires_grad], 1.0)
        opt.step()
        sched.step()
        if step == cfg.steps - 1 or (step + 1) % 300 == 0 or (cfg.two_stage and step + 1 == stage1_steps):
            last_losses = {
                "step": step + 1,
                "total": float(loss.item()),
                "e5_cos": float(l_e5_cos.item()),
                "choice": float(l_choice_v.item()),
                "pair_app": float(l_pa_v.item()),
                "noul": float(l_noul_v.item()),
                "score": float(l_score_v.item()),
            }
            print(f"  [{cfg.name}] step={step+1}/{cfg.steps} loss={last_losses['total']:.3f} e5={last_losses['e5_cos']:.3f} ch={last_losses['choice']:.3f} pa={last_losses['pair_app']:.3f} nl={last_losses['noul']:.3f} sc={last_losses['score']:.3f}", flush=True)

    train_s = time.perf_counter() - t0
    peak_vram_mib = (torch.cuda.max_memory_allocated(device) / (1024 * 1024)) if device.type == "cuda" else 0.0

    # Simulate exact INT8 quantized weights before calibrating!
    qnet = AlrV96Net(cfg, e5_subword_init).to(device)
    apply_quantized_weights_copy(net, qnet)
    cal_res = calibrate_quantized_model(qnet, tok, cfg, data_idx.texts, cal_bundle, device)
    file_bytes, cal_summary = export_model_alrsr1(qnet, tok, cfg, cal_res, out_path, train_pairs=len(data_idx.texts))
    print(f"  -> Exported {out_path.name} ({file_bytes / (1024*1024):.2f} MiB) in {train_s:.1f}s | peak_vram={peak_vram_mib:.1f} MiB | cal={cal_summary}", flush=True)
    return {
        "name": cfg.name,
        "config": asdict(cfg),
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


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["screen", "pareto", "seeds", "all"], default="all")
    parser.add_argument("--only", type=str, default="", help="Comma-separated run names to execute")
    parser.add_argument("--device", choices=["auto", "cuda", "cpu"], default="auto")
    parser.add_argument("--precision", choices=["bf16", "fp32"], default="bf16")
    args = parser.parse_args()

    if args.device == "auto":
        device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    else:
        device = torch.device(args.device)

    use_bf16 = args.precision == "bf16" and device.type == "cuda" and torch.cuda.is_bf16_supported()
    if device.type == "cuda":
        torch.backends.cuda.matmul.allow_tf32 = True
        torch.backends.cudnn.allow_tf32 = True
        torch.backends.cudnn.benchmark = True

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    print(f"ALR V9.6 Trainer | device={device} ({torch.cuda.get_device_name(device) if device.type=='cuda' else 'CPU'}) | bf16={use_bf16}", flush=True)
    v2_bundle = CACHE_DIR / "v9_6_train_bundle_v2.json"
    v2_embs = CACHE_DIR / "v9_6_train_e5_embs_v2.npy"
    train_bundle = json.loads((v2_bundle if v2_bundle.exists() else (CACHE_DIR / "v9_6_train_bundle.json")).read_text(encoding="utf-8"))
    cal_bundle = json.loads((CACHE_DIR / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    e5_embs = np.load(v2_embs if v2_embs.exists() else (CACHE_DIR / "v9_6_train_e5_embs.npy"))
    sub_npz = np.load(CACHE_DIR / "v9_5_e5_subword_init.npz")
    l12_path = CACHE_DIR / "v9_6_e5_l12_pieces_24576.npy"
    e5_l12_24k = np.load(l12_path) if l12_path.exists() else None
    print(f"Dataset loaded: texts={len(train_bundle['text_to_idx'])}, noul={len(train_bundle['noul_train'])}, l12_pieces={e5_l12_24k is not None}", flush=True)

    runs: list[RunConfig] = []
    if args.mode in ("screen", "all"):
        runs.extend([
            RunConfig(name="T0_choice_only", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=700, two_stage=True, enable_choice=True, enable_noul=False, enable_score=False),
            RunConfig(name="T1_noul_only", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=700, two_stage=True, enable_choice=False, enable_noul=True, enable_score=False),
            RunConfig(name="T2_score_only", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=700, two_stage=True, enable_choice=False, enable_noul=False, enable_score=True),
            RunConfig(name="T3_noul_plus_score", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=700, two_stage=True, enable_choice=False, enable_noul=True, enable_score=True),
            RunConfig(name="T4_multitask_e5low_nocenter", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=700, w_e5_cos=0.15, w_e5_cent=0.0, w_e5_rel=0.05, w_e5_cr=0.0, w_wordpiece=0.0, w_unif=0.0, w_emb_anchor=0.0, w_pair_app=0.0, two_stage=False, use_v96_ext=False, balance_clinc=False),
            RunConfig(name="T5_multitask_e5high_nocenter", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=700, w_e5_cent=0.0, w_e5_cr=0.0, w_wordpiece=0.0, w_pair_app=0.0, two_stage=False, use_v96_ext=False, balance_clinc=True),
            RunConfig(name="T6_v96_full", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=900, two_stage=True, use_v96_ext=True, balance_clinc=True),
        ])
    if args.mode in ("pareto", "all"):
        runs.extend([
            RunConfig(name="v96_pareto_p5m_seed11", vocab_size=16384, dim=128, num_layers=1, hidden_dir=48, ff_dim=256, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=64, steps=1400, seed=11),
            RunConfig(name="v96_pareto_p8m_seed11", vocab_size=24576, dim=192, num_layers=2, hidden_dir=72, ff_dim=384, tok_dim=48, cross_dim=48, esim_hidden=64, cross_hidden=96, steps=1600, seed=11),
            RunConfig(name="v96_primary_seed11", vocab_size=24576, dim=256, num_layers=2, hidden_dir=96, ff_dim=512, tok_dim=64, cross_dim=64, esim_hidden=96, cross_hidden=128, steps=2000, seed=11),
            RunConfig(name="v96_pareto_p16m_seed11", vocab_size=24576, dim=384, num_layers=2, hidden_dir=128, ff_dim=640, tok_dim=64, cross_dim=64, esim_hidden=128, cross_hidden=128, steps=1800, seed=11),
        ])
    if args.mode in ("seeds", "all"):
        for sd in (23, 37, 51, 71):
            runs.append(
                RunConfig(name=f"v96_primary_seed{sd}", vocab_size=24576, dim=256, num_layers=2, hidden_dir=96, ff_dim=512, tok_dim=64, cross_dim=64, esim_hidden=96, cross_hidden=128, steps=2000, seed=sd)
            )
    if args.only.strip():
        only_set = {x.strip() for x in args.only.split(",") if x.strip()}
        runs = [r for r in runs if r.name in only_set]

    # Cache V96DataIndex & Tokenizer per vocab size
    cache_by_v: dict[int, tuple[V96DataIndex, UnigramViterbiFast, np.ndarray]] = {}
    results = []
    stab_path = AUDIT_DIR / "v9.6-training-stability.json"
    if stab_path.exists():
        try:
            existing = json.loads(stab_path.read_text(encoding="utf-8"))
            results = existing.get("runs", [])
        except Exception:
            results = []
    by_name = {r["name"]: r for r in results}

    for cfg in runs:
        out_path = OUT_DIR / f"{cfg.name}.alrsr1"
        if cfg.vocab_size not in cache_by_v:
            sp_path = CACHE_DIR / f"v9_5_sp_vocab_{cfg.vocab_size}.json"
            tok = UnigramViterbiFast(sp_path)
            didx = V96DataIndex(train_bundle, e5_embs, tok, device)
            e5_init = sub_npz[f"emb_{cfg.vocab_size}"]
            cache_by_v[cfg.vocab_size] = (didx, tok, e5_init)
        didx, tok, e5_init = cache_by_v[cfg.vocab_size]
        res = train_and_export_single(cfg, didx, e5_init, tok, cal_bundle, device, use_bf16, out_path, e5_l12_pieces=e5_l12_24k)
        by_name[cfg.name] = res
        stab_path.write_text(
            json.dumps(
                {
                    "schema": 1,
                    "device": str(device),
                    "bf16": use_bf16,
                    "runs": list(by_name.values()),
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )


if __name__ == "__main__":
    main()
