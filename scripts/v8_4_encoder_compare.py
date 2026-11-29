#!/usr/bin/env python3
"""Compare the FP32 and INT8 e5-small encoders, and the compact NLI verifier.

Measures, on authorized development splits only:
  * embedding agreement between FP32 and INT8 on the same texts;
  * intent discrimination (nearest known-class centroid) on held-out rows;
  * near-topic and natural out-of-domain rejection at a matched coverage point;
  * Portuguese paraphrase separation on ASSIN2;
  * negation sensitivity on a small bilingual fixture;
  * single-request latency and model load time.

The final-test partition is never read.

Usage:
    python scripts/v8_4_encoder_compare.py
"""

from __future__ import annotations

import hashlib
import json
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parent.parent
MODELS = ROOT / "models/semantic"
DATA = ROOT / "data/datasets/dev_export"
AUDIT = ROOT / "data/audit/v8"
MAX_TOKENS = 512
BATCH = 16

NEGATION_FIXTURE = [
    ("cancel my card immediately", "please block my card right away", "do not cancel my card"),
    ("refund the duplicate charge", "I want the duplicate charge refunded", "do not refund the duplicate charge"),
    ("close my account today", "I need my account closed today", "never close my account"),
    ("block the card before the payment", "freeze the card before the transfer", "do not block the card"),
    ("cancele meu cartao agora", "bloqueie meu cartao agora", "nao cancele meu cartao"),
    ("estorne a cobranca duplicada", "quero o reembolso da cobranca duplicada", "nao estorne a cobranca"),
    ("encerre minha conta hoje", "quero fechar minha conta hoje", "nunca encerre minha conta"),
    ("bloqueie o cartao antes do pagamento", "congele o cartao antes da transferencia", "nao bloqueie o cartao"),
]


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def rows(name: str, split: str) -> list[dict]:
    path = DATA / name / f"{split}.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]


def held_out(labels: list[str], count: int = 12) -> set[str]:
    ranked = sorted((hashlib.sha256(label.encode()).hexdigest(), label) for label in labels)
    return {label for _, label in list(reversed(ranked))[:count]}


class Encoder:
    def __init__(self, slug: str):
        manifest = json.loads((MODELS / slug / "manifest.json").read_text(encoding="utf-8"))
        self.slug = slug
        self.manifest = manifest
        options = ort.SessionOptions()
        options.intra_op_num_threads = 2
        options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
        started = time.perf_counter()
        self.session = ort.InferenceSession(
            str(MODELS / slug / "model.onnx"),
            sess_options=options,
            providers=["CPUExecutionProvider"],
        )
        self.load_ms = (time.perf_counter() - started) * 1000.0
        self.tokenizer = Tokenizer.from_file(str(MODELS / slug / "tokenizer.json"))
        self.tokenizer.enable_truncation(max_length=MAX_TOKENS)
        self.tokenizer.enable_padding(pad_id=1, pad_token="<pad>")
        self.input_names = {item.name for item in self.session.get_inputs()}
        self.query_prefix = manifest["encoder"]["query_prefix"]
        self.passage_prefix = manifest["encoder"]["passage_prefix"]

    def encode(self, texts: list[str], prefix: str = "passage") -> np.ndarray:
        p = self.query_prefix if prefix == "query" else self.passage_prefix
        prepared = [p + text for text in texts]
        out: list[np.ndarray] = []
        for start in range(0, len(prepared), BATCH):
            batch = prepared[start : start + BATCH]
            encoded = self.tokenizer.encode_batch(batch, add_special_tokens=True)
            max_len = max(len(e.ids) for e in encoded)
            ids = np.zeros((len(batch), max_len), dtype=np.int64)
            mask = np.zeros((len(batch), max_len), dtype=np.int64)
            for row, item in enumerate(encoded):
                ids[row, : len(item.ids)] = item.ids
                mask[row, : len(item.attention_mask)] = item.attention_mask
            feed = {"input_ids": ids, "attention_mask": mask}
            if "token_type_ids" in self.input_names:
                feed["token_type_ids"] = np.zeros_like(ids)
            hidden = self.session.run(None, {k: v for k, v in feed.items() if k in self.input_names})[0]
            weights = mask[..., None].astype(np.float32)
            summed = (hidden * weights).sum(axis=1)
            counts = np.clip(weights.sum(axis=1), 1e-9, None)
            vectors = summed / counts
            norms = np.linalg.norm(vectors, axis=1, keepdims=True)
            out.append(vectors / np.clip(norms, 1e-12, None))
        return np.concatenate(out, axis=0)


class Nli:
    def __init__(self, slug: str):
        manifest = json.loads((MODELS / slug / "manifest.json").read_text(encoding="utf-8"))
        options = ort.SessionOptions()
        options.intra_op_num_threads = 2
        started = time.perf_counter()
        self.session = ort.InferenceSession(
            str(MODELS / slug / "model.onnx"),
            sess_options=options,
            providers=["CPUExecutionProvider"],
        )
        self.load_ms = (time.perf_counter() - started) * 1000.0
        self.tokenizer = Tokenizer.from_file(str(MODELS / slug / "tokenizer.json"))
        self.tokenizer.enable_truncation(max_length=MAX_TOKENS)
        self.tokenizer.enable_padding(pad_id=1, pad_token="<pad>")
        self.labels = manifest["labels"]
        self.input_names = {item.name for item in self.session.get_inputs()}

    def entailment(self, premises: list[str], hypotheses: list[str]) -> np.ndarray:
        encoded = self.tokenizer.encode_batch(
            list(zip(premises, hypotheses)), add_special_tokens=True
        )
        max_len = max(len(e.ids) for e in encoded)
        ids = np.zeros((len(encoded), max_len), dtype=np.int64)
        mask = np.zeros((len(encoded), max_len), dtype=np.int64)
        for row, item in enumerate(encoded):
            ids[row, : len(item.ids)] = item.ids
            mask[row, : len(item.attention_mask)] = item.attention_mask
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in self.input_names:
            feed["token_type_ids"] = np.zeros_like(ids)
        logits = self.session.run(None, {k: v for k, v in feed.items() if k in self.input_names})[0]
        logits = logits - logits.max(axis=1, keepdims=True)
        probs = np.exp(logits) / np.exp(logits).sum(axis=1, keepdims=True)
        index = self.labels.index("entailment")
        return probs[:, index]


def centroids(encoder: Encoder, texts: list[str], labels: list[str], per_label: int = 6):
    order: dict[str, list[str]] = {}
    for text, label in zip(texts, labels):
        bucket = order.setdefault(label, [])
        if len(bucket) < per_label:
            bucket.append(text)
    keys = sorted(order)
    corpus = [text for key in keys for text in order[key]]
    vectors = encoder.encode(corpus)
    table = {}
    cursor = 0
    for key in keys:
        count = len(order[key])
        mean = vectors[cursor : cursor + count].mean(axis=0)
        table[key] = mean / max(np.linalg.norm(mean), 1e-12)
        cursor += count
    return table, np.array([table[key] for key in keys]), keys


def scores(vectors: np.ndarray, matrix: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    sims = vectors @ matrix.T
    best = sims.argmax(axis=1)
    return sims.max(axis=1), best


def intent_quality(
    encoder: Encoder,
    train: list[dict],
    calibration: list[dict],
    validation: list[dict],
    extra_near: list[dict],
    extra_natural: list[dict],
    tag: str,
) -> dict:
    labels = sorted({r["label"] for r in train if not r.get("is_oos")})
    held = held_out(labels)
    known = [label for label in labels if label not in held]
    known_set = set(known)
    train_known = [r for r in train if not r.get("is_oos") and r["label"] in known_set]
    table, matrix, keys = centroids(
        encoder, [r["text"] for r in train_known], [r["label"] for r in train_known]
    )
    key_index = {key: i for i, key in enumerate(keys)}

    def subset(items, predicate, limit):
        chosen = [r for r in items if predicate(r)]
        if len(chosen) > limit:
            step = len(chosen) / limit
            chosen = [chosen[int(i * step)] for i in range(limit)]
        return chosen

    cal_id = subset(calibration, lambda r: not r.get("is_oos") and r["label"] in known_set, 300)
    val_id = subset(validation, lambda r: not r.get("is_oos") and r["label"] in known_set, 400)
    val_near = subset(validation, lambda r: not r.get("is_oos") and r["label"] in held, 250)
    val_near += subset(extra_near, lambda r: not r.get("is_oos") and r["label"] in held, 100)
    val_natural = subset([r for r in validation if r.get("is_oos")], lambda r: True, 250)
    val_natural += subset([r for r in extra_natural if r.get("is_oos")], lambda r: True, 200)

    def evaluate(items, labeled=True):
        if not items:
            return None
        vectors = encoder.encode([r["text"] for r in items])
        best_score, best_index = scores(vectors, matrix)
        predicted = [keys[i] for i in best_index]
        hits = sum(predicted[i] == items[i]["label"] for i in range(len(items))) if labeled else None
        return {"rows": len(items), "score": best_score, "predicted": predicted, "hits": hits}

    cal = evaluate(cal_id)
    threshold = float(np.quantile(cal["score"], 0.05))
    val = evaluate(val_id)
    near = evaluate(val_near, labeled=False)
    natural = evaluate(val_natural, labeled=False)
    accepted = val["score"] >= threshold
    correct = sum(
        1 for i in range(len(val["predicted"])) if accepted[i] and val["predicted"][i] == val_id[i]["label"]
    )
    return {
        "dataset": tag,
        "classes_known": len(known),
        "classes_held_out": sorted(held),
        "threshold_for_95pct_calibration_coverage": threshold,
        "raw_accuracy": val["hits"] / len(val_id),
        "coverage": float(accepted.mean()),
        "selective_accuracy": correct / max(int(accepted.sum()), 1),
        "near_rows": len(val_near),
        "near_far": float((near["score"] >= threshold).mean()) if val_near else None,
        "natural_rows": len(val_natural),
        "natural_far": float((natural["score"] >= threshold).mean()) if val_natural else None,
        "centroid_agreement_with_other_model": None,
    }


def balanced(items: list[dict], per_class: int) -> list[dict]:
    positive = [r for r in items if r["entailment"] == "entailment"][:per_class]
    negative = [r for r in items if r["entailment"] != "entailment"][:per_class]
    return sorted(positive + negative, key=lambda r: r["id"])


def assin2(encoder: Encoder) -> dict:
    train = balanced(rows("assin2", "calibration"), 150)
    validation = balanced(rows("assin2", "validation"), 125)

    def pairs(items):
        premise = encoder.encode([r["premise"] for r in items])
        hypothesis = encoder.encode([r["hypothesis"] for r in items])
        similarity = (premise * hypothesis).sum(axis=1)
        labels = np.array([r["entailment"] == "entailment" for r in items])
        return similarity, labels

    cal_similarity, cal_labels = pairs(train)
    best = (0.5, 0.0)
    for threshold in np.linspace(0.5, 0.995, 100):
        accuracy = float(((cal_similarity >= threshold) == cal_labels).mean())
        if accuracy > best[1] + 1e-12:
            best = (float(threshold), accuracy)
    val_similarity, val_labels = pairs(validation)
    return {
        "calibration_rows": len(train),
        "validation_rows": len(validation),
        "threshold": best[0],
        "calibration_accuracy": best[1],
        "validation_accuracy": float(((val_similarity >= best[0]) == val_labels).mean()),
        "positive_rows": int(val_labels.sum()),
        "language": "pt-BR",
    }


def negation(encoder: Encoder) -> dict:
    originals = [row[0] for row in NEGATION_FIXTURE]
    paraphrases = [row[1] for row in NEGATION_FIXTURE]
    negations = [row[2] for row in NEGATION_FIXTURE]
    a, b, c = encoder.encode(originals), encoder.encode(paraphrases), encoder.encode(negations)
    positive = (a * b).sum(axis=1)
    negative = (a * c).sum(axis=1)
    margins = positive - negative
    return {
        "pairs": len(NEGATION_FIXTURE),
        "mean_paraphrase_similarity": float(positive.mean()),
        "mean_negation_similarity": float(negative.mean()),
        "separated": int((margins > 0).sum()),
        "separation_rate": float((margins > 0).mean()),
        "mean_margin": float(margins.mean()),
    }


def latency(encoder: Encoder, words: int, repeats: int = 10) -> dict:
    text = " ".join(["refund payment card customer help duplicate charge status"] * (words // 8 + 1))
    encoder.encode([text])
    samples = []
    for _ in range(repeats):
        started = time.perf_counter()
        encoder.encode([text])
        samples.append((time.perf_counter() - started) * 1000.0)
    samples.sort()
    return {
        "words": words,
        "repeats": repeats,
        "p50_ms": samples[len(samples) // 2],
        "p95_ms": samples[min(len(samples) - 1, int(len(samples) * 0.95))],
        "min_ms": samples[0],
    }


def main() -> int:
    banking_train = rows("banking77", "train")
    banking_cal = rows("banking77", "calibration")
    banking_val = rows("banking77", "validation")
    clinc_train = rows("clinc150", "train")
    clinc_cal = rows("clinc150", "calibration")
    clinc_val = rows("clinc150", "validation")

    fp32 = Encoder("e5-small")
    int8 = Encoder("e5-small-int8")

    agreement_texts = [r["text"] for r in banking_val[:200]] + [r["text"] for r in clinc_val[:200]]
    agreement_texts += [r["premise"] for r in rows("assin2", "validation")[:100]]
    v32 = fp32.encode(agreement_texts)
    v8 = int8.encode(agreement_texts)
    cosine = (v32 * v8).sum(axis=1)
    agreement = {
        "texts": len(agreement_texts),
        "mean_cosine": float(cosine.mean()),
        "min_cosine": float(cosine.min()),
        "p1_cosine": float(np.quantile(cosine, 0.01)),
        "fraction_at_least_0_99": float((cosine >= 0.99).mean()),
        "fraction_at_least_0_95": float((cosine >= 0.95).mean()),
    }

    models = {}
    for encoder in [fp32, int8]:
        banking = intent_quality(
            encoder, banking_train, banking_cal, banking_val, [], clinc_val, "banking77"
        )
        clinc = intent_quality(
            encoder, clinc_train, clinc_cal, clinc_val, [], banking_val, "clinc150"
        )
        models[encoder.slug] = {
            "slug": encoder.slug,
            "model_bytes": encoder.manifest["files"][0]["bytes"],
            "model_sha256": encoder.manifest["files"][0]["sha256"],
            "load_ms": encoder.load_ms,
            "banking77": banking,
            "clinc150": clinc,
            "assin2": assin2(encoder),
            "negation": negation(encoder),
            "latency": {"short": latency(encoder, 8), "medium": latency(encoder, 32), "long": latency(encoder, 128)},
        }

    nli = Nli("minilmv2-l6-mnli")
    validation = balanced(rows("assin2", "validation"), 125)
    started = time.perf_counter()
    probs = nli.entailment([r["premise"] for r in validation], [r["hypothesis"] for r in validation])
    nli_ms = (time.perf_counter() - started) * 1000.0 / len(validation)
    labels = np.array([r["entailment"] == "entailment" for r in validation])
    predicted = probs >= 0.5
    nli_result = {
        "slug": "minilmv2-l6-mnli",
        "layers": 6,
        "role": "entailment verifier, not an embedding encoder",
        "model_bytes": (MODELS / "minilmv2-l6-mnli/model.onnx").stat().st_size,
        "load_ms": nli.load_ms,
        "assin2_validation_accuracy": float((predicted == labels).mean()),
        "assin2_rows": len(validation),
        "per_pair_ms": nli_ms,
        "license": json.loads((MODELS / "minilmv2-l6-mnli/manifest.json").read_text())["license"],
    }

    quantization = {
        "meta": {
            "generated_by": "scripts/v8_4_encoder_compare.py",
            "reproduction": "python scripts/v8_4_quantize.py && python scripts/v8_4_encoder_compare.py",
            "source_model": "intfloat/multilingual-e5-small@614241f622f53c4eeff9890bdc4f31cfecc418b3",
            "source_license": fp32.manifest["license"],
            "partitions_used": ["train", "calibration", "validation"],
            "final_test_accessed": False,
        },
        "source": {
            "bytes": fp32.manifest["files"][0]["bytes"],
            "sha256": fp32.manifest["files"][0]["sha256"],
        },
        "converted": {
            "slug": "e5-small-int8",
            "bytes": int8.manifest["files"][0]["bytes"],
            "sha256": int8.manifest["files"][0]["sha256"],
            "quantization": int8.manifest.get("quantization"),
        },
        "size_ratio": int8.manifest["files"][0]["bytes"] / fp32.manifest["files"][0]["bytes"],
        "embedding_agreement": agreement,
        "quality_by_model": models,
        "conclusion": (
            "Dynamic INT8 preserves embeddings closely but must be judged on decision quality, "
            "not size. See quality_by_model for matched-coverage accuracy and FAR."
        ),
    }

    comparison = {
        "meta": {
            "generated_by": "scripts/v8_4_encoder_compare.py",
            "git_revision": subprocess_rev(),
            "hardware": {"logical_cpus": __import__("os").cpu_count(), "provider": "CPUExecutionProvider"},
            "toolchain": {
                "onnxruntime": ort.__version__,
                "numpy": np.__version__,
                "python": __import__("sys").version.split()[0],
            },
            "warning": "Public benchmarks. Encoders may have seen this vocabulary during pretraining; this is not an unseen-generalization claim.",
        },
        "embedding_models": models,
        "embedding_agreement_fp32_vs_int8": agreement,
        "semantic_verifiers": [nli_result],
        "third_encoder": {
            "status": "unavailable",
            "reason": (
                "No second embedding architecture is installed and verified locally. The two local NLI "
                "graphs do not export pooled sentence embeddings, and this iteration does not download "
                "new weights implicitly. E5 FP32 vs E5 INT8 is a precision comparison, not an "
                "architecture comparison; MiniLMv2-L6 is included as a genuinely different compact "
                "model for entailment verification."
            ),
        },
    }

    AUDIT.mkdir(parents=True, exist_ok=True)
    (AUDIT / "v8.4-quantization.json").write_text(json.dumps(quantization, indent=2) + "\n", encoding="utf-8")
    (AUDIT / "v8.4-encoder-comparison.json").write_text(json.dumps(comparison, indent=2) + "\n", encoding="utf-8")
    print(
        json.dumps(
            {
                "quantization": {
                    "source_bytes": quantization["source"]["bytes"],
                    "int8_bytes": quantization["converted"]["bytes"],
                    "ratio": quantization["size_ratio"],
                    "agreement": agreement["mean_cosine"],
                },
                "banking_fp32": models["e5-small"]["banking77"],
                "banking_int8": models["e5-small-int8"]["banking77"],
                "clinc_fp32": models["e5-small"]["clinc150"],
                "clinc_int8": models["e5-small-int8"]["clinc150"],
                "nli": nli_result,
            },
            indent=2,
        )
    )
    return 0


def subprocess_rev() -> str:
    import subprocess

    try:
        return subprocess.run(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, check=True, capture_output=True, text=True
        ).stdout.strip()
    except Exception:
        return "unknown"


if __name__ == "__main__":
    raise SystemExit(main())
