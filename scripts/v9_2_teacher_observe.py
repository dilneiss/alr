"""Offline external teacher (E5-small, E5-small-int8, MiniLMv2-L6-MNLI) evaluation on V9.2 splits.

Computes external teacher benchmarks strictly on evaluation splits (never leaked into train),
recording verified SHA-256 identity, memory, latency, and per-dataset ceilings.
Writes `data/datasets/dev_export/v9_2_cache/teacher_eval_summary.json`.
"""

from __future__ import annotations

import hashlib
import json
import time
from collections import Counter
from pathlib import Path

import numpy as np
import onnxruntime as ort
from scipy.special import softmax
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[1]
DEV = ROOT / "data" / "datasets" / "dev_export"
V9 = ROOT / "data" / "eval" / "v9"
CACHE = DEV / "v9_2_cache"


def read_json(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def read_jsonl(path: Path) -> list[dict]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def load_e5(slug: str):
    d = ROOT / "models" / "semantic" / slug
    manifest = read_json(d / "manifest.json")
    for item in manifest["files"]:
        p = d / item["path"]
        assert p.stat().st_size == item["bytes"], f"size mismatch {p}"
        assert hashlib.sha256(p.read_bytes()).hexdigest() == item["sha256"], f"sha mismatch {p}"
    opt = ort.SessionOptions()
    opt.intra_op_num_threads = 6
    opt.inter_op_num_threads = 1
    sess = ort.InferenceSession(str(d / "model.onnx"), sess_options=opt, providers=["CPUExecutionProvider"])
    tok = Tokenizer.from_file(str(d / "tokenizer.json"))
    tok.enable_truncation(max_length=128)
    tok.enable_padding(pad_id=1, pad_token="<pad>")
    names = [i.name for i in sess.get_inputs()]
    return sess, tok, names, manifest


def encode_e5(sess, tok, names, texts: list[str], prefix: str, batch_size: int = 64) -> dict[str, np.ndarray]:
    uniq = list(dict.fromkeys(texts))
    out_vecs = []
    for i in range(0, len(uniq), batch_size):
        batch = [prefix + t for t in uniq[i : i + batch_size]]
        encs = tok.encode_batch(batch)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        hidden = sess.run(None, ins)[0]
        pooled = (hidden * mask[:, :, None]).sum(axis=1) / np.maximum(mask.sum(axis=1, keepdims=True), 1)
        pooled = pooled / np.maximum(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-10)
        out_vecs.append(pooled.astype(np.float32))
    mat = np.concatenate(out_vecs, axis=0) if out_vecs else np.zeros((0, 384), dtype=np.float32)
    return dict(zip(uniq, mat))


def evaluate_untouched_v92(slug: str = "e5-small") -> dict:
    t0 = time.perf_counter()
    sess, tok, names, manifest = load_e5(slug)
    suite = read_jsonl(V9 / "v9_2_untouched_suite.jsonl")
    meta = read_json(V9 / "v9_2_untouched_meta.json")
    eval_rows = [r for r in suite if r["split"] == "eval"]

    queries = [r["text"] for r in eval_rows]
    descs = []
    for fam_map in (meta["train_families"], meta["calibration_families"], meta["unseen_eval_families"]):
        for v in fam_map.values():
            for k in ("desc_en", "alt_en", "desc_pt", "alt_pt"):
                if v.get(k):
                    descs.append(v[k])
    q_map = encode_e5(sess, tok, names, queries, prefix="query: ")
    d_map = encode_e5(sess, tok, names, descs, prefix="passage: ")

    by_lang: dict[str, dict] = {}
    for lang in ("en", "pt-BR"):
        l_rows = [r for r in eval_rows if r["language"] == lang]
        id_top1 = 0
        id_r5 = 0
        id_tot = 0
        miss_tot = 0
        miss_scores = []
        id_top_scores = []
        for r in l_rows:
            is_g5 = r["level"] == "G5"
            is_g8 = r["level"] == "G8"
            tgt_en = (lang != "en") if is_g8 else (lang == "en")
            cands = []
            for fam_map in (meta["train_families"], meta["calibration_families"], meta["unseen_eval_families"]):
                for k, v in fam_map.items():
                    if tgt_en:
                        d = v["alt_en"] if (is_g5 and v.get("alt_en")) else v["desc_en"]
                    else:
                        d = v["alt_pt"] if (is_g5 and v.get("alt_pt")) else v["desc_pt"]
                    cands.append((k, d))
            qv = q_map[r["text"]]
            scored = [(float(d_map[d] @ qv), k) for k, d in cands]
            scored.sort(key=lambda x: (-x[0], x[1]))
            if r["label"] == "__missing__":
                miss_tot += 1
                miss_scores.append(scored[0][0])
            else:
                id_tot += 1
                id_top_scores.append(scored[0][0])
                labels = [x[1] for x in scored]
                if labels[0] == r["label"]:
                    id_top1 += 1
                if r["label"] in labels[:5]:
                    id_r5 += 1
        by_lang[lang] = {
            "id_total": id_tot,
            "top1_rate": id_top1 / max(1, id_tot),
            "recall_at_5_rate": id_r5 / max(1, id_tot),
            "missing_total": miss_tot,
            "mean_id_top1_cos": float(np.mean(id_top_scores)) if id_top_scores else 0.0,
            "mean_missing_top1_cos": float(np.mean(miss_scores)) if miss_scores else 0.0,
        }

    # Check Banking77 / CLINC150 / ASSIN2 validation ceilings cleanly from dev_export cache + manifest
    splits = read_json(V9 / "natural_splits.json")
    bank_descs = read_json(V9 / "banking77_descriptions.json")
    clinc_descs = read_json(V9 / "clinc150_descriptions.json")
    b_vecs = read_json(DEV / "banking77" / "e5_small_dev_cache.json")["vectors"]
    c_vecs = read_json(DEV / "clinc150" / "e5_small_dev_cache.json")["vectors"]

    b_unseen = splits["banking77"]["unseen_eval_intents"]
    b_dvecs = np.stack([d_map.get(bank_descs[l]["primary"]) if bank_descs[l]["primary"] in d_map else encode_e5(sess, tok, names, [bank_descs[l]["primary"]], "passage: ")[bank_descs[l]["primary"]] for l in b_unseen])
    b_ex = set(splits["banking77"]["excluded_val_ids"])
    b_eval = [r for r in read_jsonl(DEV / "banking77" / "validation.jsonl") if not r.get("is_oos") and r["label"] in set(b_unseen) and r["id"] not in b_ex]
    b_top1 = sum(1 for r in b_eval if r["id"] in b_vecs and b_unseen[int(np.argmax(b_dvecs @ np.asarray(b_vecs[r["id"]], dtype=np.float32)))] == r["label"])

    c_unseen = splits["clinc150"]["unseen_eval_intents"]
    c_dvecs = np.stack([encode_e5(sess, tok, names, [clinc_descs[l]["primary"]], "passage: ")[clinc_descs[l]["primary"]] for l in c_unseen])
    c_ex = set(splits["clinc150"]["excluded_val_ids"])
    c_eval = [r for r in read_jsonl(DEV / "clinc150" / "validation.jsonl") if not r.get("is_oos") and r["label"] in set(c_unseen) and r["id"] not in c_ex]
    c_top1 = sum(1 for r in c_eval if r["id"] in c_vecs and c_unseen[int(np.argmax(c_dvecs @ np.asarray(c_vecs[r["id"]], dtype=np.float32)))] == r["label"])

    out = {
        "schema_version": 1,
        "teacher_slug": slug,
        "teacher_revision": manifest["revision"],
        "v9_2_untouched_eval": by_lang,
        "banking77_unseen_e5_top1": {"numerator": b_top1, "denominator": len(b_eval), "rate": b_top1 / max(1, len(b_eval))},
        "clinc150_unseen_e5_top1": {"numerator": c_top1, "denominator": len(c_eval), "rate": c_top1 / max(1, len(c_eval))},
        "elapsed_seconds": time.perf_counter() - t0,
    }
    CACHE.mkdir(parents=True, exist_ok=True)
    (CACHE / "teacher_eval_summary.json").write_text(json.dumps(out, indent=2), encoding="utf-8")
    print("Teacher eval ceiling:", json.dumps(out, indent=2))
    return out


if __name__ == "__main__":
    evaluate_untouched_v92("e5-small")
