#!/usr/bin/env python3
"""Compare named V9.9.2 ALRSR1 parameters, not byte offsets in JSON envelopes.

The format and tensor names follow v9_6_train_pytorch.export_model_alrsr1;
row dequantization follows v9_8_calibrate_and_train._dequant_qmat. This is
an artifact comparison, not a Python/Rust inference or decision parity test.

Usage: python scripts/v9_9_2_verify_weights.py > /path/to/new-report.json
The frozen audit is deliberately never overwritten by this script.
"""

from __future__ import annotations

import base64
import binascii
import hashlib
import json
import struct
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
AUDIT = ROOT / "data" / "audit" / "v9" / "v9.9.2"
BASE_MODEL = ROOT / "data" / "models" / "v9_7" / "v97_primary_seed11.alrsr1"
CANDIDATES_DIR = ROOT / "models" / "frozen" / "v9.9.2" / "candidates"
SEEDS = (22, 23, 37, 51, 71)
MAGIC = b"ALRSR1\x00\x00"

V95_Q = ("pos_emb", "sent_proj", "tok_proj", "xa_proj", "esim_w",
         "cross_hidden_w")
V95_FLOAT = ("emb_scale", "ln0_g", "ln0_b", "conv_w", "conv_b",
             "ln1_g", "ln1_b", "attn_pool_w", "attn_pool_b", "cls_mix",
             "sent_bias", "tok_bias", "xa_bias", "esim_b", "cross_hidden_b",
             "w_cross_choice", "b_cross_choice", "w_nli", "b_nli",
             "w_cross_score", "b_cross_score")
LAYER_Q = ("w_ih_f", "w_hh_f", "w_ih_b", "w_hh_b", "proj_o", "ff_w1", "ff_w2")
LAYER_FLOAT = ("b_ih_f", "b_hh_f", "b_ih_b", "b_hh_b", "proj_o_b",
               "ln_gru_g", "ln_gru_b", "ff_b1", "ff_b2", "ln_ff_g", "ln_ff_b")
NOUL_Q = ("xa_proj", "esim_w", "cross_hidden_w")
NOUL_FLOAT = ("xa_bias", "esim_b", "cross_hidden_b")
V95_META = ("schema", "model_tag", "dim", "tok_dim", "cross_dim",
            "esim_hidden", "cross_hidden", "max_seq_len", "unk_id",
            "sp_pieces", "sp_scores", "layers", "choice_gate", "noul_cal",
            "score_head")
V96_META = ("schema", "sent_mean", "accept_weights_v96", "accept_bias_v96",
            "accept_threshold_v96", "min_pair_app_floor",
            "min_cos_centered_floor", "platt_a_v96", "platt_b_v96")


def require_keys(obj: object, fields: set[str], name: str, *, exact: bool = True) -> dict:
    if not isinstance(obj, dict):
        raise ValueError(f"{name}: expected object")
    missing = fields - obj.keys()
    extra = obj.keys() - fields if exact else set()
    if missing or extra:
        raise ValueError(f"{name}: missing={sorted(missing)} unexpected={sorted(extra)}")
    return obj


def positive_int(value: object, name: str) -> int:
    if type(value) is not int or value <= 0:
        raise ValueError(f"{name}: expected positive integer")
    return value


def floating(value: object, shape: tuple[int, ...], name: str) -> np.ndarray:
    try:
        result = np.asarray(value, dtype=np.float32)
    except (TypeError, ValueError, OverflowError) as exc:
        raise ValueError(f"{name}: invalid floating parameter") from exc
    if result.shape != shape or not np.isfinite(result).all():
        raise ValueError(f"{name}: expected finite float32 shape {shape}, got {result.shape}")
    return result


def quantized(value: object, shape: tuple[int, int], name: str) -> tuple[np.ndarray, np.ndarray]:
    qm = require_keys(value, {"rows", "cols", "scales", "data"}, name)
    rows = positive_int(qm["rows"], f"{name}.rows")
    cols = positive_int(qm["cols"], f"{name}.cols")
    if (rows, cols) != shape:
        raise ValueError(f"{name}: expected shape {shape}, got {(rows, cols)}")
    scales = floating(qm["scales"], (rows,), f"{name}.scales")
    if np.any(scales <= 0):
        raise ValueError(f"{name}: scales must be positive")
    try:
        data = base64.b64decode(qm["data"], validate=True)
    except (TypeError, ValueError, binascii.Error) as exc:
        raise ValueError(f"{name}: invalid base64 data") from exc
    if len(data) != rows * cols:
        raise ValueError(f"{name}: expected {rows * cols} quantized bytes, got {len(data)}")
    return np.frombuffer(data, dtype=np.int8).reshape(shape), scales


def parse_artifact(path: Path) -> dict:
    """Validate envelope, checksum and complete known parameter schema."""
    raw = path.read_bytes()
    if len(raw) < 50 or raw[:8] != MAGIC:
        raise ValueError(f"{path}: invalid or truncated ALRSR1 envelope")
    version, section_length = struct.unpack_from("<HI", raw, 8)
    if version != 1 or section_length != len(raw) - 14 - 32:
        raise ValueError(f"{path}: unsupported version or section length")
    if hashlib.sha256(raw[:-32]).digest() != raw[-32:]:
        raise ValueError(f"{path}: checksum mismatch")
    meta_len = struct.unpack_from("<I", raw, 14)[0]
    if meta_len > section_length - 4:
        raise ValueError(f"{path}: invalid metadata length")
    try:
        spec = json.loads(raw[18:18 + meta_len].decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise ValueError(f"{path}: invalid JSON metadata") from exc
    require_keys(spec, {"repr_version", "v95", "subword_scales", "subword_buckets",
                        "dim", "provenance"}, str(path), exact=False)
    repr_version = spec["repr_version"]
    if type(repr_version) is not int or repr_version not in (6, 7):
        raise ValueError(f"{path}: unsupported representation version {repr_version}")
    v95 = require_keys(spec["v95"], set(V95_META + V95_Q + V95_FLOAT) |
                       ({"v96"} if repr_version == 7 else set()), "v95")
    if v95["schema"] != 1:
        raise ValueError("v95: unsupported schema")
    d = positive_int(v95["dim"], "v95.dim")
    td = positive_int(v95["tok_dim"], "v95.tok_dim")
    xd = positive_int(v95["cross_dim"], "v95.cross_dim")
    eh = positive_int(v95["esim_hidden"], "v95.esim_hidden")
    ch = positive_int(v95["cross_hidden"], "v95.cross_hidden")
    seq_len = positive_int(v95["max_seq_len"], "v95.max_seq_len")
    buckets = positive_int(spec["subword_buckets"], "subword_buckets")
    if spec["dim"] != d or len(v95["sp_pieces"]) != buckets or len(v95["sp_scores"]) != buckets:
        raise ValueError("v95: incompatible embedding dimensions or tokenizer")
    if not isinstance(v95["layers"], list) or not v95["layers"]:
        raise ValueError("v95.layers: expected nonempty list")
    tensors: dict[str, tuple[str, object]] = {}

    def add_q(name: str, obj: dict, key: str, shape: tuple[int, int]) -> None:
        tensors[name] = ("quantized", quantized(obj[key], shape, name))

    def add_f(name: str, obj: dict, key: str, shape: tuple[int, ...]) -> None:
        tensors[name] = ("float32", floating(obj[key], shape, name))

    q_shapes = {"pos_emb": (seq_len, d), "sent_proj": (384, d),
                "tok_proj": (td, d), "xa_proj": (xd, d),
                "esim_w": (eh, 4 * xd), "cross_hidden_w": (ch, 4 * eh)}
    f_shapes = {"emb_scale": (), "ln0_g": (d,), "ln0_b": (d,),
                "conv_w": (3 * d,), "conv_b": (d,), "ln1_g": (d,), "ln1_b": (d,),
                "attn_pool_w": (d,), "attn_pool_b": (), "cls_mix": (),
                "sent_bias": (384,), "tok_bias": (td,), "xa_bias": (xd,),
                "esim_b": (eh,), "cross_hidden_b": (ch,),
                "w_cross_choice": (ch,), "b_cross_choice": (),
                "w_nli": (3, ch), "b_nli": (3,),
                "w_cross_score": (ch,), "b_cross_score": ()}
    for key, shape in q_shapes.items():
        add_q(f"v95.{key}", v95, key, shape)
    for key, shape in f_shapes.items():
        add_f(f"v95.{key}", v95, key, shape)

    for index, layer in enumerate(v95["layers"]):
        prefix = f"v95.layers[{index}]"
        layer = require_keys(layer, set(LAYER_Q + LAYER_FLOAT) |
                             {"hidden_dir", "ff_dim"}, prefix)
        hd = positive_int(layer["hidden_dir"], f"{prefix}.hidden_dir")
        ff = positive_int(layer["ff_dim"], f"{prefix}.ff_dim")
        lq = {"w_ih_f": (3 * hd, d), "w_hh_f": (3 * hd, hd),
              "w_ih_b": (3 * hd, d), "w_hh_b": (3 * hd, hd),
              "proj_o": (d, 2 * hd), "ff_w1": (ff, d), "ff_w2": (d, ff)}
        lf = {"b_ih_f": (3 * hd,), "b_hh_f": (3 * hd,),
              "b_ih_b": (3 * hd,), "b_hh_b": (3 * hd,),
              "proj_o_b": (d,), "ln_gru_g": (d,), "ln_gru_b": (d,),
              "ff_b1": (ff,), "ff_b2": (d,), "ln_ff_g": (d,), "ln_ff_b": (d,)}
        for key, shape in lq.items():
            add_q(f"{prefix}.{key}", layer, key, shape)
        for key, shape in lf.items():
            add_f(f"{prefix}.{key}", layer, key, shape)

    if repr_version == 7:
        v96 = require_keys(v95["v96"], set(V96_META) |
                           {"w_pair_app", "b_pair_app", "noul_cross"}, "v95.v96")
        if v96["schema"] != 1:
            raise ValueError("v95.v96: unsupported schema")
        add_f("v95.v96.w_pair_app", v96, "w_pair_app", (ch,))
        add_f("v95.v96.b_pair_app", v96, "b_pair_app", ())
        nc = require_keys(v96["noul_cross"], set(NOUL_Q + NOUL_FLOAT),
                          "v95.v96.noul_cross")
        for key, shape in (("xa_proj", (xd, d)), ("esim_w", (eh, 4 * xd)),
                           ("cross_hidden_w", (ch, 4 * eh))):
            add_q(f"v95.v96.noul_cross.{key}", nc, key, shape)
        for key, shape in (("xa_bias", (xd,)), ("esim_b", (eh,)),
                           ("cross_hidden_b", (ch,))):
            add_f(f"v95.v96.noul_cross.{key}", nc, key, shape)

    # The trailing bytes are row-major quantized embeddings, not JSON.
    subword = raw[18 + meta_len:-32]
    if len(subword) != buckets * d:
        raise ValueError(f"{path}: expected {buckets * d} subword bytes, got {len(subword)}")
    scales = floating(spec["subword_scales"], (buckets,), "subword_scales")
    if np.any(scales <= 0):
        raise ValueError("subword_scales: scales must be positive")
    tensors["subword_embedding"] = (
        "quantized", (np.frombuffer(subword, dtype=np.int8).reshape(buckets, d), scales)
    )
    provenance = require_keys(spec["provenance"], {"seed", "epochs"}, "provenance",
                              exact=False)
    positive_int(provenance["seed"], "provenance.seed")
    positive_int(provenance["epochs"], "provenance.epochs")
    return {"sha256": hashlib.sha256(raw).hexdigest(), "bytes": len(raw),
            "envelope_version": version, "repr_version": repr_version,
            "model_tag": v95["model_tag"], "provenance": provenance,
            "architecture": (d, td, xd, eh, ch, seq_len, buckets,
                             tuple((l["hidden_dir"], l["ff_dim"]) for l in v95["layers"])),
            "tokenizer": (v95["sp_pieces"], v95["sp_scores"]),
            "tensors": tensors}


def compare_tensors(base: dict, candidate: dict) -> dict:
    if base["repr_version"] != candidate["repr_version"]:
        raise ValueError("representation versions differ")
    if base["architecture"] != candidate["architecture"]:
        raise ValueError("tensor architecture differs")
    if base["tokenizer"] != candidate["tokenizer"]:
        raise ValueError("tokenizer differs; parameter-only comparison is invalid")
    bt, ct = base["tensors"], candidate["tensors"]
    if bt.keys() != ct.keys():
        raise ValueError("named tensor inventory differs")
    per_tensor = {}
    for name in sorted(bt):
        kind, b = bt[name]
        other_kind, c = ct[name]
        if kind != other_kind:
            raise ValueError(f"{name}: tensor types differ")
        if kind == "quantized":
            bq, bs = b
            cq, cs = c
            if bq.shape != cq.shape or bs.shape != cs.shape:
                raise ValueError(f"{name}: tensor shapes differ")
            # Chunk the embedding: no copy of the full 6M-element fp32 array.
            changed = int(np.count_nonzero(bq != cq))
            scale_changed = int(np.count_nonzero(bs != cs))
            dequant_changed = 0
            absolute_sum = 0.0
            largest = 0.0
            for start in range(0, bq.shape[0], 1024):
                stop = start + 1024
                bv = bq[start:stop].astype(np.float32) * bs[start:stop, None]
                cv = cq[start:stop].astype(np.float32) * cs[start:stop, None]
                delta = np.abs(bv.astype(np.float64) - cv.astype(np.float64))
                dequant_changed += int(np.count_nonzero(delta))
                absolute_sum += float(np.sum(delta))
                largest = max(largest, float(np.max(delta)))
            per_tensor[name] = {
                "kind": "int8_per_row",
                "shape": list(bq.shape),
                "quantized_values_changed": changed,
                "scales_changed": scale_changed,
                "dequantized_values_changed": dequant_changed,
                "mean_abs_dequantized_difference": absolute_sum / bq.size,
                "max_abs_dequantized_difference": largest,
            }
        else:
            if b.shape != c.shape:
                raise ValueError(f"{name}: tensor shapes differ")
            diff = np.abs(b.astype(np.float64) - c.astype(np.float64))
            per_tensor[name] = {
                "kind": "float32",
                "shape": list(b.shape),
                "values_changed": int(np.count_nonzero(diff)),
                "mean_abs_difference": float(np.mean(diff)),
                "max_abs_difference": float(np.max(diff)),
            }
    changed = sum(
        (item["dequantized_values_changed"] if item["kind"] == "int8_per_row"
         else item["values_changed"]) > 0 for item in per_tensor.values()
    )
    return {"tensor_count": len(per_tensor), "changed_tensor_count": changed,
            "per_tensor": per_tensor}


def verify(runs: dict, base_path: Path, candidates_dir: Path) -> dict:
    report = {
        "schema": 2, "round": "v9.9.2", "stage": "named_weights_verification",
        "status": "failed", "candidates": {},
        "scope": "Exported network parameters only; calibration and inference are not measured.",
        "inference_parity": {"python_checkpoint_vs_export": None,
                             "python_vs_rust_raw": None, "final_decisions": None,
                             "reason": "No Python checkpoint or shared Python/Rust inference "
                                       "inputs and outputs were compared."},
    }
    try:
        if runs["round"] != "v9.9.2" or runs["steps"] != 600 or sorted(runs["seeds"]) != list(SEEDS):
            raise ValueError("training run round, 600 refinement steps, or seeds do not match")
        if len(runs["runs"]) != len(SEEDS):
            raise ValueError("training run entries missing or duplicated")
        entries = {r["seed"]: r for r in runs["runs"]}
        if len(entries) != len(SEEDS) or sorted(entries) != list(SEEDS):
            raise ValueError("training run entries missing or duplicated")
        base = parse_artifact(base_path)
        if base["sha256"] != runs["base_model_sha256"]:
            raise ValueError("base model SHA-256 differs from training record")
        if base["bytes"] != runs["base_model_bytes"]:
            raise ValueError("base model size differs from training record")
        if base["provenance"]["seed"] != 11 or base["provenance"]["epochs"] != 2000:
            raise ValueError("base provenance seed/epochs differ from recorded baseline")
        report["base"] = {"sha256": base["sha256"], "bytes": base["bytes"],
                          "envelope_version": base["envelope_version"],
                          "repr_version": base["repr_version"],
                          "export_provenance_seed": base["provenance"]["seed"],
                          "export_provenance_epochs": base["provenance"]["epochs"]}
        for seed in SEEDS:
            entry = entries[seed]
            name = f"v9_9_2_candidate_seed{seed}.alrsr1"
            path = candidates_dir / name
            try:
                if entry["status"] != "success" or entry["steps"] != runs["steps"]:
                    raise ValueError("training record status/steps mismatch")
                if entry["base_model_sha256"] != base["sha256"]:
                    raise ValueError("candidate training base hash mismatch")
                if entry["candidate"].replace("\\", "/") != (
                    f"models/frozen/v9.9.2/candidates/{name}"
                ):
                    raise ValueError("candidate path does not identify expected artifact")
                candidate = parse_artifact(path)
                if candidate["sha256"] != entry["candidate_sha256"]:
                    raise ValueError("candidate SHA-256 differs from training record")
                if candidate["bytes"] != entry["candidate_bytes"]:
                    raise ValueError("candidate size differs from training record")
                if candidate["provenance"]["seed"] != seed or candidate["model_tag"] != entry["tag"]:
                    raise ValueError("exported candidate seed/tag mismatch")
                comparison = compare_tensors(base, candidate)
                if not comparison["changed_tensor_count"]:
                    raise ValueError("no dequantized/floating learned parameters changed")
                report["candidates"][str(seed)] = {
                    "status": "verified", "sha256": candidate["sha256"],
                    "bytes": candidate["bytes"], "envelope_version": candidate["envelope_version"],
                    "repr_version": candidate["repr_version"],
                    "refinement_steps_reported": entry["steps"],
                    "export_provenance_seed": candidate["provenance"]["seed"],
                    "export_provenance_epochs": candidate["provenance"]["epochs"],
                    "export_epochs_equal_reported_refinement_steps":
                        candidate["provenance"]["epochs"] == entry["steps"],
                    "comparison": comparison,
                }
            except (OSError, ValueError, KeyError, TypeError) as exc:
                report["candidates"][str(seed)] = {"status": "failed", "error": str(exc)}
        report["status"] = ("verified" if all(
            c["status"] == "verified" for c in report["candidates"].values()
        ) else "failed")
    except (OSError, ValueError, KeyError, TypeError) as exc:
        report["error"] = str(exc)
    return report


def main() -> int:
    try:
        runs = json.loads((AUDIT / "training-runs.json").read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        runs = {}
        print(f"Training record unavailable: {exc}", file=sys.stderr)
    report = verify(runs, BASE_MODEL, CANDIDATES_DIR)
    print(json.dumps(report, indent=2, allow_nan=False))
    return 0 if report["status"] == "verified" else 1


if __name__ == "__main__":
    raise SystemExit(main())
