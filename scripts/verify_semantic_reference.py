#!/usr/bin/env python
"""Numerical-equivalence check for the Rust semantic backend.

Runs the same ONNX artifacts through the Python reference stack (onnxruntime +
HF tokenizers), applying the contract declared in each manifest: query/passage
prefixes, attention-mask mean pooling, L2 normalization, and the label order
from `config.json`. Compares the result with the vectors emitted by
`cargo run -p alr-semantic --example reference_vectors`.

Usage:
    python scripts/verify_semantic_reference.py
"""

import json
import sys
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "data" / "audit" / "v4-reference-rust.json"
E5 = ROOT / "models" / "semantic" / "e5-small"
NLI = ROOT / "models" / "semantic" / "minilmv2-l6-mnli"
OUT = ROOT / "data" / "audit" / "v4-reference-equivalence.json"


def encode(session, tokenizer, texts, prefix, max_len=512):
    tokenizer.enable_truncation(max_length=max_len)
    tokenizer.enable_padding(length=None)
    encs = tokenizer.encode_batch([prefix + t for t in texts])
    width = max(len(e.ids) for e in encs)
    ids = np.zeros((len(encs), width), dtype=np.int64)
    mask = np.zeros((len(encs), width), dtype=np.int64)
    for i, e in enumerate(encs):
        ids[i, : len(e.ids)] = e.ids
        mask[i, : len(e.attention_mask)] = e.attention_mask
    feeds = {"input_ids": ids, "attention_mask": mask}
    names = {i.name for i in session.get_inputs()}
    if "token_type_ids" in names:
        feeds["token_type_ids"] = np.zeros_like(ids)
    hidden = session.run(None, feeds)[0]
    m = mask[:, :, None].astype(np.float32)
    pooled = (hidden * m).sum(1) / m.sum(1)
    norm = np.linalg.norm(pooled, axis=1, keepdims=True)
    return pooled / np.maximum(norm, 1e-12)


def main():
    if not RUST.exists():
        sys.exit(f"missing {RUST}; run the reference_vectors example first")
    rust = json.loads(RUST.read_text(encoding="utf-8"))

    e5_tok = Tokenizer.from_file(str(E5 / "tokenizer.json"))
    e5 = ort.InferenceSession(str(E5 / "model.onnx"), providers=["CPUExecutionProvider"])
    q = encode(e5, e5_tok, [rust["query"]], "query: ")[0]
    ps = encode(e5, e5_tok, rust["passages"], "passage: ")

    nli_tok = Tokenizer.from_file(str(NLI / "tokenizer.json"))
    nli = ort.InferenceSession(str(NLI / "model.onnx"), providers=["CPUExecutionProvider"])
    labels = list(json.loads((NLI / "config.json").read_text(encoding="utf-8"))["id2label"].values())

    rows = []
    for row in rust["nli"]:
        feature = nli_tok.encode(row["premise"], row["hypothesis"])
        ids = np.array([feature.ids], dtype=np.int64)
        mask = np.array([feature.attention_mask], dtype=np.int64)
        logits = nli.run(None, {"input_ids": ids, "attention_mask": mask})[0][0]
        exp = np.exp(logits - logits.max())
        probs = exp / exp.sum()
        mapping = {label: float(p) for label, p in zip(labels, probs)}
        reference_label = max(mapping, key=mapping.get)
        rows.append(
            {
                "hypothesis": row["hypothesis"],
                "rust_label": row["label"],
                "reference_label": reference_label,
                "agrees": reference_label == row["label"],
                "max_abs_probability_delta": max(
                    abs(mapping[k] - row["probabilities"][k]) for k in mapping
                ),
            }
        )

    rust_q = np.array(rust["query_vector"], dtype=np.float32)
    rust_p = np.array(rust["passage_vectors"], dtype=np.float32)
    report = {
        "encoder_model": rust["encoder_model"],
        "nli_model": rust["nli_model"],
        "tokenizer_equivalence": {
            "query_tokens": e5_tok.encode("query: " + rust["query"]).tokens,
            "reference_token_count": len(e5_tok.encode("query: " + rust["query"]).ids),
        },
        "embedding": {
            "max_abs_component_delta": float(np.abs(q - rust_q).max()),
            "max_abs_component_delta_passages": float(np.abs(ps - rust_p).max()),
            "cosine_identity_delta": float(
                abs(float(q @ ps[0]) - float(rust["cosines"][0]))
            ),
            "l2_norm_reference": float(np.linalg.norm(q)),
        },
        "nli": rows,
        "nli_all_labels_agree": all(r["agrees"] for r in rows),
        "tolerance": {"embedding_component": 1e-3, "nli_probability": 1e-3},
    }
    report["embedding_within_tolerance"] = (
        report["embedding"]["max_abs_component_delta"] <= 1e-3
        and report["embedding"]["max_abs_component_delta_passages"] <= 1e-3
    )
    report["nli_within_tolerance"] = all(
        r["max_abs_probability_delta"] <= 1e-3 for r in rows
    )
    OUT.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({k: report[k] for k in (
        "embedding_within_tolerance", "nli_within_tolerance", "nli_all_labels_agree")}, indent=2))
    print(json.dumps(report["embedding"], indent=2))
    for r in rows:
        print(r["rust_label"], r["reference_label"], f"{r['max_abs_probability_delta']:.2e}", r["hypothesis"][:50])


if __name__ == "__main__":
    main()
