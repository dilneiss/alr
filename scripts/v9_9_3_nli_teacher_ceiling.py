#!/usr/bin/env python3
"""V9.9.3: is the licensed local mDeBERTa-MNLI cross-encoder a stronger teacher than the
E5-small bi-encoder on the exact zero-shot pool protocol?

Mandate section 6 requires benchmarking available licensed local teachers before
distilling one. `teacher-ceiling.json` shows E5-small reaches only 0.543 Banking77 /
0.763 CLINC150 top-1, i.e. below the 0.90 research target for Banking77. A cross-encoder
that scores (query, description) jointly is the natural alternative supervision source.

Premise = query, hypothesis = candidate description. Top-1 is the candidate with the
highest entailment probability. Calibration partitions are included so the number can be
compared on the same pools the runtime calibrates on.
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
MODEL_DIR = ROOT / "models" / "semantic" / "mdeberta-mnli"


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def read_jsonl(path: Path) -> list[dict]:
    with path.open(encoding="utf-8") as fh:
        return [json.loads(line) for line in fh if line.strip()]


class Nli:
    def __init__(self) -> None:
        self.tok = tokenizers.Tokenizer.from_file(str(MODEL_DIR / "tokenizer.json"))
        self.tok.enable_truncation(max_length=192)
        self.tok.enable_padding(pad_id=1, pad_token="[PAD]")
        self.sess = ort.InferenceSession(str(MODEL_DIR / "model.onnx"), providers=["CPUExecutionProvider"])
        self.inputs = {i.name for i in self.sess.get_inputs()}

    def entail(self, pairs: list[tuple[str, str]], batch: int = 16) -> np.ndarray:
        out = []
        for st in range(0, len(pairs), batch):
            chunk = pairs[st : st + batch]
            enc = self.tok.encode_batch([(a, b) for a, b in chunk])
            ids = np.array([e.ids for e in enc], dtype=np.int64)
            mask = np.array([e.attention_mask for e in enc], dtype=np.int64)
            feeds = {"input_ids": ids, "attention_mask": mask}
            if "token_type_ids" in self.inputs:
                feeds["token_type_ids"] = np.array([e.type_ids for e in enc], dtype=np.int64)
            logits = self.sess.run(None, feeds)[0].astype(np.float64)
            probs = np.exp(logits - logits.max(axis=1, keepdims=True))
            probs /= probs.sum(axis=1, keepdims=True)
            out.append(probs)
        return np.concatenate(out, axis=0)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="data/audit/v9/v9.9.3/nli-teacher-ceiling.json")
    ap.add_argument("--desc", choices=["primary", "paraphrase"], default="primary")
    ap.add_argument("--entail-index", type=int, default=2)
    ap.add_argument("--max-queries", type=int, default=300)
    args = ap.parse_args()

    splits = json.loads((ROOT / "data/eval/v9/natural_splits.json").read_text(encoding="utf-8"))
    bank = json.loads((ROOT / "data/eval/v9/banking77_descriptions.json").read_text(encoding="utf-8"))
    clinc = json.loads((ROOT / "data/eval/v9/clinc150_descriptions.json").read_text(encoding="utf-8"))
    nli = Nli()

    def view(domain: str, split: str, intents_key: str, excluded_key: str) -> dict:
        meta = splits[domain]
        intents = meta[intents_key]
        excluded = set(meta[excluded_key])
        descs = bank if domain == "banking77" else clinc
        rows = [
            r
            for r in read_jsonl(ROOT / f"data/datasets/dev_export/{domain}/{split}.jsonl")
            if not r.get("is_oos") and r["label"] in set(intents) and r["id"] not in excluded
        ][: args.max_queries]
        cand_texts = [descs[l][args.desc] for l in intents]
        pairs = [(r["text"], c) for r in rows for c in cand_texts]
        probs = nli.entail(pairs)[:, args.entail_index].reshape(len(rows), len(cand_texts))
        pred = np.argmax(probs, axis=1)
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
        "question": "Is the local mDeBERTa-MNLI cross-encoder a stronger zero-shot teacher than E5-small?",
        "teacher": {
            "model_id": "mdeberta-mnli (local ONNX)",
            "path": str(MODEL_DIR.relative_to(ROOT)).replace("\\", "/"),
            "sha256": sha256(MODEL_DIR / "model.onnx"),
            "description_field": args.desc,
            "score": f"softmax(logits)[{args.entail_index}] with premise=query, hypothesis=description",
        },
        "protocol": {
            "same_pools_as_runtime": True,
            "protected_final_data_used": False,
            "exposed_development_evidence": True,
            "max_queries": args.max_queries,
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
