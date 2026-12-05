#!/usr/bin/env python3
"""V9.9.3 teacher-quality ceiling on the exact Banking77/CLINC150 zero-shot protocol.

Mandate section 6: never distill a teacher whose quality ceiling is below the target, and
measure the teacher on legitimate development-selection data. This script embeds the same
queries and candidate descriptions the runtime sees, using the licensed local
`intfloat/multilingual-e5-small` ONNX model already in `models/semantic/e5-small`
(SHA-256 verified against its manifest), and reports zero-shot top-1 per partition.

If the teacher is far below the 0.90 research target, no student of it can reach that
target, and the limiting factor is the supervision/representation pair, not the
acceptance head or the rerank weights.
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path

import numpy as np
import onnxruntime as ort
import tokenizers

ROOT = Path(__file__).resolve().parent.parent
MODEL_DIR = ROOT / "models" / "semantic" / "e5-small"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


class E5:
    def __init__(self) -> None:
        self.tok = tokenizers.Tokenizer.from_file(str(MODEL_DIR / "tokenizer.json"))
        self.tok.enable_truncation(max_length=128)
        self.tok.enable_padding(pad_id=1, pad_token="<pad>")
        self.sess = ort.InferenceSession(
            str(MODEL_DIR / "model.onnx"), providers=["CPUExecutionProvider"]
        )
        self.inputs = {i.name for i in self.sess.get_inputs()}
        self.cache: dict[str, np.ndarray] = {}

    def embed(self, texts: list[str], prefix: str, batch: int = 32) -> np.ndarray:
        out = []
        for st in range(0, len(texts), batch):
            chunk = [prefix + t for t in texts[st : st + batch]]
            enc = self.tok.encode_batch(chunk)
            ids = np.array([e.ids for e in enc], dtype=np.int64)
            mask = np.array([e.attention_mask for e in enc], dtype=np.int64)
            feeds = {"input_ids": ids, "attention_mask": mask}
            if "token_type_ids" in self.inputs:
                feeds["token_type_ids"] = np.zeros_like(ids)
            hidden = self.sess.run(None, feeds)[0]
            m = mask[..., None].astype(np.float32)
            pooled = (hidden * m).sum(axis=1) / np.maximum(m.sum(axis=1), 1e-6)
            out.append(pooled / np.maximum(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-9))
        return np.concatenate(out, axis=0)


def read_jsonl(path: Path) -> list[dict]:
    with path.open(encoding="utf-8") as fh:
        return [json.loads(line) for line in fh if line.strip()]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="data/audit/v9/v9.9.3/teacher-ceiling.json")
    ap.add_argument("--desc", choices=["primary", "paraphrase"], default="primary")
    args = ap.parse_args()

    splits = json.loads((ROOT / "data/eval/v9/natural_splits.json").read_text(encoding="utf-8"))
    bank = json.loads((ROOT / "data/eval/v9/banking77_descriptions.json").read_text(encoding="utf-8"))
    clinc = json.loads((ROOT / "data/eval/v9/clinc150_descriptions.json").read_text(encoding="utf-8"))
    e5 = E5()

    def view(domain: str, split: str, intents_key: str, excluded_key: str) -> dict:
        meta = splits[domain]
        intents = meta[intents_key]
        excluded = set(meta[excluded_key])
        descs = bank if domain == "banking77" else clinc
        rows = [
            r
            for r in read_jsonl(ROOT / f"data/datasets/dev_export/{domain}/{split}.jsonl")
            if not r.get("is_oos") and r["label"] in set(intents) and r["id"] not in excluded
        ]
        cand_texts = [descs[l][args.desc] for l in intents]
        q = e5.embed([r["text"] for r in rows], "query: ")
        c = e5.embed(cand_texts, "passage: ")
        sims = q @ c.T
        pred = np.argmax(sims, axis=1)
        gold = np.array([intents.index(r["label"]) for r in rows])
        return {
            "n": len(rows),
            "k": len(intents),
            "top1": round(float((pred == gold).mean()), 6),
            "gold_in_candidates": 1.0,
        }

    out = {
        "schema": 1,
        "round": "v9.9.3",
        "question": "What zero-shot top-1 does the licensed local E5 teacher reach on the exact runtime protocol?",
        "teacher": {
            "model_id": "intfloat/multilingual-e5-small",
            "path": str(MODEL_DIR.relative_to(ROOT)).replace("\\", "/"),
            "sha256": sha256(MODEL_DIR / "model.onnx"),
            "dimension": 384,
            "description_field": args.desc,
        },
        "protocol": {
            "same_pools_as_runtime": True,
            "query_prefix": "query: ",
            "passage_prefix": "passage: ",
            "protected_final_data_used": False,
            "exposed_development_evidence": True,
        },
        "splits": {
            "bank_cal": view("banking77", "calibration", "calibration_intents", "excluded_cal_ids"),
            "eval_bank": view("banking77", "validation", "unseen_eval_intents", "excluded_val_ids"),
            "clinc_cal": view("clinc150", "calibration", "calibration_intents", "excluded_cal_ids"),
            "eval_clinc": view("clinc150", "validation", "unseen_eval_intents", "excluded_val_ids"),
        },
    }
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(out["splits"], indent=2))
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
