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
import os
from collections import defaultdict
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
    def __init__(self, model_dir: Path) -> None:
        config = json.loads((model_dir / "config.json").read_text(encoding="utf-8"))
        labels = {str(v).lower(): int(k) for k, v in config["id2label"].items()}
        if set(labels) != {"entailment", "neutral", "contradiction"}:
            raise ValueError("Unexpected NLI label mapping")
        self.entail_index = labels["entailment"]
        self.tok = tokenizers.Tokenizer.from_file(str(model_dir / "tokenizer.json"))
        self.tok.enable_truncation(max_length=192)
        pad_id = int(config["pad_token_id"])
        pad_token = self.tok.id_to_token(pad_id)
        if pad_token is None:
            raise ValueError("Invalid configured pad token")
        self.tok.enable_padding(pad_id=pad_id, pad_token=pad_token)
        options = ort.SessionOptions()
        options.intra_op_num_threads = min(8, max(1, (os.cpu_count() or 2) // 2))
        options.inter_op_num_threads = 1
        self.sess = ort.InferenceSession(str(model_dir / "model.onnx"), sess_options=options, providers=["CPUExecutionProvider"])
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
    ap.add_argument("--model", choices=["mdeberta-mnli", "minilmv2-l6-mnli"], default="mdeberta-mnli")
    ap.add_argument("--cal-only", action="store_true")
    ap.add_argument("--per-intent", type=int, default=0)
    ap.add_argument("--max-queries", type=int, default=300)
    args = ap.parse_args()

    splits = json.loads((ROOT / "data/eval/v9/natural_splits.json").read_text(encoding="utf-8"))
    bank = json.loads((ROOT / "data/eval/v9/banking77_descriptions.json").read_text(encoding="utf-8"))
    clinc = json.loads((ROOT / "data/eval/v9/clinc150_descriptions.json").read_text(encoding="utf-8"))
    model_dir = ROOT / "models" / "semantic" / args.model
    if Path(args.out).exists():
        raise SystemExit("Refusing to overwrite previous experiment")
    nli = Nli(model_dir)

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
        if args.per_intent:
            groups = defaultdict(list)
            for row in rows:
                groups[row["label"]].append(row)
            rows = [row for label in intents for row in groups[label][:args.per_intent]]
        rows = rows[:args.max_queries]
        if not rows:
            raise ValueError(f"Empty teacher evaluation: {domain}/{split}")
        cand_texts = [descs[l][args.desc] for l in intents]
        pairs = [(r["text"], c) for r in rows for c in cand_texts]
        probs = nli.entail(pairs)[:, nli.entail_index].reshape(len(rows), len(cand_texts))
        pred = np.argmax(probs, axis=1)
        gold = np.array([intents.index(r["label"]) for r in rows])
        return {
            "n": len(rows),
            "k": len(intents),
            "top1": round(float((pred == gold).mean()), 6),
            "gold_in_candidates": 1.0,
        }

    views = {
        "bank_cal": view("banking77", "calibration", "calibration_intents", "excluded_cal_ids"),
        "clinc_cal": view("clinc150", "calibration", "calibration_intents", "excluded_cal_ids"),
    }
    if not args.cal_only:
        views["eval_bank"] = view("banking77", "validation", "unseen_eval_intents", "excluded_val_ids")
        views["eval_clinc"] = view("clinc150", "validation", "unseen_eval_intents", "excluded_val_ids")
    out = {
        "schema": 1,
        "round": "v9.9.3",
        "question": "Is the local mDeBERTa-MNLI cross-encoder a stronger zero-shot teacher than E5-small?",
        "teacher": {
            "model_id": args.model + " (local ONNX)",
            "path": model_dir.relative_to(ROOT).as_posix(),
            "sha256": sha256(model_dir / "model.onnx"),
            "config_sha256": sha256(model_dir / "config.json"),
            "description_field": args.desc,
            "score": f"softmax(logits)[{nli.entail_index}] with premise=query, hypothesis=description",
        },
        "protocol": {
            "same_pools_as_runtime": True,
            "protected_final_data_used": False,
            "exposed_development_evidence": True,
            "max_queries": args.max_queries,
            "per_intent": args.per_intent,
            "calibration_only": args.cal_only,
        },
        "splits": views,
    }
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(out["splits"], indent=2))
    print(f"wrote {args.out}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
