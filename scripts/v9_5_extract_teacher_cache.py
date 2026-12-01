#!/usr/bin/env python3
"""
Extract strictly leak-free TRAIN and CALIBRATION teacher bundles for ALR V9.5:
1. Subword initialization weights from `models/semantic/e5-small/model.onnx`
   (`embeddings.word_embeddings.weight`) for SP_V95 pruned vocabs (16384, 24576, 32768).
2. `e5-small` [384] L2-normalized teacher sentence embeddings over unique CLEAN TRAIN texts
   (strictly filtered to train intents & train splits; zero cal/eval/sealed exposure).
3. `mdeberta-mnli` + `minilmv2-l6-mnli` 3-way NLI teacher logits over clean TRAIN NLI /
   ASSIN2 / Score pairs for D0..D7 negative-transfer-filtering ablations.

Outputs:
- data/cache/v9_5_e5_subword_init.npz
- data/cache/v9_5_train_bundle.json
- data/cache/v9_5_train_e5_embs.npy
- data/cache/v9_5_cal_bundle.json
"""

import json
import re
import time
import unicodedata
from pathlib import Path
import numpy as np
import onnx
from onnx import numpy_helper
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parent.parent
MODELS_DIR = ROOT / "models" / "semantic"
EVAL_DIR = ROOT / "data" / "eval" / "v9"
DEV_DIR = ROOT / "data" / "datasets" / "dev_export"
CACHE_DIR = ROOT / "data" / "cache"


def fold_norm(s: str) -> str:
    s = unicodedata.normalize("NFKD", s.lower())
    s = "".join(c for c in s if unicodedata.category(c) != "Mn")
    return " ".join(re.findall(r"[a-z0-9]+", s))


def batch_encode_e5(sess: ort.InferenceSession, tok: Tokenizer, texts: list[str], prefix: str, batch_size: int = 64) -> np.ndarray:
    tok.enable_padding(pad_id=1, pad_token="<pad>")
    tok.enable_truncation(max_length=96)
    input_names = {i.name for i in sess.get_inputs()}
    outs = []
    for start in range(0, len(texts), batch_size):
        chunk = [f"{prefix}{t}" for t in texts[start : start + batch_size]]
        encs = tok.encode_batch(chunk)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            feed["token_type_ids"] = np.zeros_like(ids)
        hidden = sess.run(None, feed)[0]  # [B, L, 384]
        mask_f = mask[:, :, None].astype(np.float32)
        pooled = (hidden * mask_f).sum(axis=1) / np.clip(mask_f.sum(axis=1), 1.0, None)
        norms = np.linalg.norm(pooled, axis=1, keepdims=True)
        pooled = pooled / np.clip(norms, 1e-8, None)
        outs.append(pooled.astype(np.float32))
    return np.vstack(outs) if outs else np.zeros((0, 384), dtype=np.float32)


def batch_nli_logits(sess: ort.InferenceSession, tok: Tokenizer, pairs: list[tuple[str, str]], batch_size: int = 32) -> np.ndarray:
    if not pairs:
        return np.zeros((0, 3), dtype=np.float32)
    pad_id = tok.token_to_id("<pad>")
    if pad_id is None:
        pad_id = 0
    tok.enable_padding(pad_id=pad_id, pad_token="<pad>")
    tok.enable_truncation(max_length=128)
    input_names = {i.name for i in sess.get_inputs()}
    outs = []
    for start in range(0, len(pairs), batch_size):
        chunk = pairs[start : start + batch_size]
        encs = tok.encode_batch(chunk)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            feed["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        logits = sess.run(None, feed)[0]
        # Softmax
        e = np.exp(logits - logits.max(axis=1, keepdims=True))
        probs = e / np.clip(e.sum(axis=1, keepdims=True), 1e-8, None)
        outs.append(probs.astype(np.float32))
    return np.vstack(outs)


def augment_typo_pt_en(text: str, rng: np.random.Generator) -> str:
    """Create mild typo / stripped-accent perturbation cleanly on TRAIN texts ONLY."""
    # Remove accents ~50% of time
    if rng.random() < 0.55:
        text = "".join(c for c in unicodedata.normalize("NFD", text) if unicodedata.category(c) != "Mn")
    words = text.split()
    if len(words) >= 4:
        idx = int(rng.integers(0, len(words)))
        w = words[idx]
        if len(w) >= 5 and w.isalpha():
            # Duplicate last vowel/char or drop one middle char
            if rng.random() < 0.5:
                words[idx] = w + w[-1]
            else:
                k = int(rng.integers(1, len(w) - 1))
                words[idx] = w[:k] + w[k + 1 :]
    return " ".join(words)


def main():
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    t0 = time.perf_counter()

    # 1. Extract exact word_embeddings weight matrix from e5-small/model.onnx
    print("Extracting subword embedding table from models/semantic/e5-small/model.onnx...")
    e5_onnx_path = MODELS_DIR / "e5-small" / "model.onnx"
    onnx_model = onnx.load(str(e5_onnx_path))
    emb_tensor = None
    for init in onnx_model.graph.initializer:
        if init.name == "embeddings.word_embeddings.weight":
            emb_tensor = numpy_helper.to_array(init).astype(np.float32)
            break
    assert emb_tensor is not None, "Missing embeddings.word_embeddings.weight in e5-small"
    print(f"Loaded e5 word_embeddings shape={emb_tensor.shape}")

    init_dict = {}
    for sz in [16384, 24576, 32768]:
        sp = json.loads((CACHE_DIR / f"v9_5_sp_vocab_{sz}.json").read_text(encoding="utf-8"))
        orig_ids = np.array([p["e5_orig_id"] for p in sp["pieces"]], dtype=np.int64)
        sub_emb = emb_tensor[orig_ids]  # [sz, 384]
        init_dict[f"emb_{sz}"] = sub_emb.astype(np.float32)
        init_dict[f"orig_ids_{sz}"] = orig_ids
    np.savez_compressed(CACHE_DIR / "v9_5_e5_subword_init.npz", **init_dict)
    del onnx_model, emb_tensor
    print(f"Saved v9_5_e5_subword_init.npz ({time.perf_counter() - t0:.2f}s)")

    # 2. Gather strict leak-free TRAIN and CALIBRATION datasets
    ns = json.loads((EVAL_DIR / "natural_splits.json").read_text(encoding="utf-8"))
    b77_tr_intents = set(ns["banking77"]["train_intents"])
    b77_cal_intents = set(ns["banking77"]["calibration_intents"])
    b77_ev_intents = set(ns["banking77"]["unseen_eval_intents"])

    c150_tr_intents = set(ns["clinc150"]["train_intents"])
    c150_cal_intents = set(ns["clinc150"]["calibration_intents"])
    c150_ev_intents = set(ns["clinc150"]["unseen_eval_intents"])

    assert not (b77_tr_intents & b77_ev_intents)
    assert not (c150_tr_intents & c150_ev_intents)

    b77_descs = json.loads((EVAL_DIR / "banking77_descriptions.json").read_text(encoding="utf-8"))
    c150_descs = json.loads((EVAL_DIR / "clinc150_descriptions.json").read_text(encoding="utf-8"))

    # Load forbidden eval strings (to assert ZERO contamination)
    forbidden_eval = set()
    for fn in [
        "v9_5_multilingual_suite.jsonl",
        "v9_4_score_suite.jsonl",
        "v9_3_reasoning_suite.jsonl",
        "v9_2_untouched_suite.jsonl",
        "v9_1_bilingual_suite.jsonl",
        "v9_bilingual_suite.jsonl",
    ]:
        p = EVAL_DIR / fn
        if p.exists():
            for line in p.read_text(encoding="utf-8").splitlines():
                if not line.strip():
                    continue
                r = json.loads(line)
                if r.get("split") in ("eval", "validation"):
                    for k in ("text", "state", "premise"):
                        if isinstance(r.get(k), str) and len(r[k].split()) >= 3:
                            forbidden_eval.add(fold_norm(r[k]))

    # --- Build Choice Train Pools ---
    rng = np.random.default_rng(2026095)
    choice_pools_train = {}

    # Pool A: Banking77 TRAIN intents ONLY (47 intents)
    b77_cands_tr = []
    for lbl in sorted(b77_tr_intents):
        d = b77_descs[lbl]
        b77_cands_tr.append({
            "label": lbl,
            "primary": d["primary"],
            "paraphrase": d["paraphrase"],
            "short": " ".join(d["primary"].split()[:6]),
            "label_only": lbl.replace("_", " "),
            "verbose": f"Banking workflow procedure: {d['primary']}. Handle according to account policy.",
        })
    b77_queries_tr = []
    for line in (DEV_DIR / "banking77" / "train.jsonl").read_text(encoding="utf-8").splitlines():
        r = json.loads(line)
        if r.get("label") in b77_tr_intents:
            b77_queries_tr.append({"text": r["text"], "label": r["label"], "lang": "en"})
    # Cap per intent deterministically to balance (say up to 24 per intent = ~1128 rows)
    by_lbl = {}
    for q in b77_queries_tr:
        by_lbl.setdefault(q["label"], []).append(q)
    b77_balanced = []
    for lbl in sorted(by_lbl):
        items = by_lbl[lbl][:30]
        b77_balanced.extend(items)
    choice_pools_train["banking77_tr"] = {"candidates": b77_cands_tr, "queries": b77_balanced}

    # Pool B: CLINC150 TRAIN intents ONLY (90 intents)
    c150_cands_tr = []
    for lbl in sorted(c150_tr_intents):
        d = c150_descs[lbl]
        c150_cands_tr.append({
            "label": lbl,
            "primary": d["primary"],
            "paraphrase": d["paraphrase"],
            "short": " ".join(d["primary"].split()[:6]),
            "label_only": lbl.replace("_", " "),
            "verbose": f"Standard assistant request: {d['primary']}. Verify inputs before acting.",
        })
    c150_queries_tr = []
    c150_oos_tr = []
    for line in (DEV_DIR / "clinc150" / "train.jsonl").read_text(encoding="utf-8").splitlines():
        r = json.loads(line)
        if r.get("is_oos", False):
            c150_oos_tr.append({"text": r["text"], "label": "__missing__", "lang": "en"})
        elif r.get("label") in c150_tr_intents:
            c150_queries_tr.append({"text": r["text"], "label": r["label"], "lang": "en"})
    by_lbl_c = {}
    for q in c150_queries_tr:
        by_lbl_c.setdefault(q["label"], []).append(q)
    c150_balanced = []
    for lbl in sorted(by_lbl_c):
        c150_balanced.extend(by_lbl_c[lbl][:24])
    choice_pools_train["clinc150_tr"] = {"candidates": c150_cands_tr, "queries": c150_balanced}

    # Pool C: V9.1 Bilingual Intent TRAIN split ONLY
    v91_meta = json.loads((EVAL_DIR / "v9_1_bilingual_meta.json").read_text(encoding="utf-8")) if (EVAL_DIR / "v9_1_bilingual_meta.json").exists() else {}
    v91_train_rows = []
    v91_cands_map = {}
    for line in (EVAL_DIR / "v9_1_bilingual_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") == "train":
            lbl = r["label"]
            lang = r["language"]
            v91_cands_map.setdefault(lbl, {"label": lbl})
            if lang == "en":
                v91_cands_map[lbl]["en"] = r.get("description", lbl)
                v91_cands_map[lbl]["en_alt"] = r.get("alt_description", r.get("description", lbl))
            else:
                v91_cands_map[lbl]["pt"] = r.get("description", lbl)
                v91_cands_map[lbl]["pt_alt"] = r.get("alt_description", r.get("description", lbl))
            v91_train_rows.append({"text": r["text"], "label": lbl, "lang": lang})
    v91_cands_en = []
    v91_cands_pt = []
    for lbl in sorted(v91_cands_map):
        info = v91_cands_map[lbl]
        if "en" in info:
            v91_cands_en.append({
                "label": lbl,
                "primary": info["en"],
                "paraphrase": info.get("en_alt", info["en"]),
                "short": " ".join(info["en"].split()[:6]),
                "label_only": lbl.replace("_", " "),
                "verbose": f"Support action: {info['en']}. Follow standard verification policy.",
            })
        if "pt" in info:
            v91_cands_pt.append({
                "label": lbl,
                "primary": info["pt"],
                "paraphrase": info.get("pt_alt", info["pt"]),
                "short": " ".join(info["pt"].split()[:6]),
                "label_only": lbl.replace("_", " "),
                "verbose": f"Procedimento de atendimento: {info['pt']}. Conferir dados antes de executar.",
            })
    choice_pools_train["v91_en_tr"] = {
        "candidates": v91_cands_en,
        "queries": [q for q in v91_train_rows if q["lang"] == "en" and any(c["label"] == q["label"] for c in v91_cands_en)],
    }
    choice_pools_train["v91_pt_tr"] = {
        "candidates": v91_cands_pt,
        "queries": [q for q in v91_train_rows if q["lang"] != "en" and any(c["label"] == q["label"] for c in v91_cands_pt)],
    }

    # Pool D: V9.5 Clean Multilingual Suite TRAIN split ONLY (16 isolated train families: EN, PT-BR, Cross-Lingual!)
    v95_meta = json.loads((EVAL_DIR / "v9_5_multilingual_meta.json").read_text(encoding="utf-8"))
    v95_tf = v95_meta["train_families"]
    v95_cands_en = [
        {
            "label": k,
            "primary": v95_tf[k]["desc_en"],
            "paraphrase": v95_tf[k]["alt_en"],
            "short": " ".join(v95_tf[k]["desc_en"].split()[:6]),
            "label_only": k.replace("tr_", "").replace("_", " "),
            "verbose": f"Workflow: {v95_tf[k]['desc_en']}. Log audit evidence.",
        }
        for k in sorted(v95_tf)
    ]
    v95_cands_pt = [
        {
            "label": k,
            "primary": v95_tf[k]["desc_pt"],
            "paraphrase": v95_tf[k]["alt_pt"],
            "short": " ".join(v95_tf[k]["desc_pt"].split()[:6]),
            "label_only": k.replace("tr_", "").replace("_", " "),
            "verbose": f"Fluxo padrao: {v95_tf[k]['desc_pt']}. Registrar evidencia de auditoria.",
        }
        for k in sorted(v95_tf)
    ]
    v95_tr_en, v95_tr_pt, v95_tr_cross_en_pt, v95_tr_cross_pt_en = [], [], [], []
    for line in (EVAL_DIR / "v9_5_multilingual_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") == "train" and r.get("task") == "choice":
            if r["language"] == "en" and r["candidate_language"] == "en":
                v95_tr_en.append({"text": r["text"], "label": r["label"], "lang": "en"})
            elif r["language"] != "en" and r["candidate_language"] != "en":
                v95_tr_pt.append({"text": r["text"], "label": r["label"], "lang": "pt-BR"})
            elif r["language"] == "en":
                v95_tr_cross_en_pt.append({"text": r["text"], "label": r["label"], "lang": "en"})
            else:
                v95_tr_cross_pt_en.append({"text": r["text"], "label": r["label"], "lang": "pt-BR"})
            # Synthetic typo/no-accent train augmentation (100% inside train split!)
            if rng.random() < 0.5:
                noisy = augment_typo_pt_en(r["text"], rng)
                if r["language"] == "en" and r["candidate_language"] == "en":
                    v95_tr_en.append({"text": noisy, "label": r["label"], "lang": "en", "augmented": True})
                elif r["language"] != "en" and r["candidate_language"] != "en":
                    v95_tr_pt.append({"text": noisy, "label": r["label"], "lang": "pt-BR", "augmented": True})

    choice_pools_train["v95_en_tr"] = {"candidates": v95_cands_en, "queries": v95_tr_en}
    choice_pools_train["v95_pt_tr"] = {"candidates": v95_cands_pt, "queries": v95_tr_pt}
    choice_pools_train["v95_cross_en2pt_tr"] = {"candidates": v95_cands_pt, "queries": v95_tr_cross_en_pt}
    choice_pools_train["v95_cross_pt2en_tr"] = {"candidates": v95_cands_en, "queries": v95_tr_cross_pt_en}

    # --- Build Contrastive Semantic Pairs (including ASSIN2 train PT-BR + cross-lingual EN<->PT!) ---
    bi_pairs = []
    # Cross-lingual parallel candidate descriptions from V9.5 train families (16 train families * 2 styles = 32 clean parallel pairs!)
    for k in sorted(v95_tf):
        bi_pairs.append({"a": v95_tf[k]["desc_en"], "b": v95_tf[k]["desc_pt"], "lang_a": "en", "lang_b": "pt-BR", "source": "v95_cross_tr"})
        bi_pairs.append({"a": v95_tf[k]["alt_en"], "b": v95_tf[k]["alt_pt"], "lang_a": "en", "lang_b": "pt-BR", "source": "v95_cross_tr"})
    # Parallel query EN <-> PT-BR descriptions from V9.1 train families
    for c_en in v91_cands_en:
        lbl = c_en["label"]
        match_pt = next((c for c in v91_cands_pt if c["label"] == lbl), None)
        if match_pt:
            bi_pairs.append({"a": c_en["primary"], "b": match_pt["primary"], "lang_a": "en", "lang_b": "pt-BR", "source": "v91_cross_tr"})
            bi_pairs.append({"a": c_en["paraphrase"], "b": match_pt["paraphrase"], "lang_a": "en", "lang_b": "pt-BR", "source": "v91_cross_tr"})

    # ASSIN2 clean TRAIN pairs: stratify entailment vs none (ASSIN2 train is sorted by class!)
    assin_ent_nli, assin_none_nli = [], []
    assin_ent_sts, assin_none_sts = [], []
    for idx, line in enumerate((DEV_DIR / "assin2" / "train.jsonl").read_text(encoding="utf-8").splitlines()):
        r = json.loads(line)
        prem, hyp = r["premise"], r["hypothesis"]
        sim = float(r["similarity"])
        ent = r["entailment"].lower()
        rel = "ENTAILMENT" if ent in ("entailment", "paraphrase") else "NEUTRAL"
        row_nli = {
            "state": prem,
            "proposition": hyp,
            "gold_relation": rel,
            "language": "pt-BR",
            "similarity": sim,
            "source": "assin2_tr",
        }
        if rel == "ENTAILMENT":
            assin_ent_nli.append(row_nli)
            if len(assin_ent_sts) < 600:
                assin_ent_sts.append({"premise": prem, "hypothesis": hyp, "norm_score": (sim - 1.0) / 4.0, "source": "assin2_sts_tr"})
        else:
            assin_none_nli.append(row_nli)
            if len(assin_none_sts) < 600:
                assin_none_sts.append({"premise": prem, "hypothesis": hyp, "norm_score": (sim - 1.0) / 4.0, "source": "assin2_sts_tr"})
        if sim >= 4.0 or rel == "ENTAILMENT":
            if len(bi_pairs) < 3500:
                bi_pairs.append({"a": prem, "b": hyp, "lang_a": "pt-BR", "lang_b": "pt-BR", "source": "assin2_tr"})
    rng.shuffle(assin_ent_nli)
    rng.shuffle(assin_none_nli)
    assin_nli_train = assin_ent_nli[:350] + assin_none_nli[:350]
    rng.shuffle(assin_nli_train)
    assin_sts_train = assin_ent_sts + assin_none_sts
    rng.shuffle(assin_sts_train)

    # --- Build Noul 3-Way / 4-State TRAIN pairs (curated V9.3 train + ASSIN2 train + clean negation/paraphrase train) ---
    noul_train = []
    v93_nn_map = {}
    v93_nn_queries = []
    for line in (EVAL_DIR / "v9_3_reasoning_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") != "train":
            continue
        if r.get("task") == "noul_4state" and "state" in r and "proposition" in r:
            noul_train.append({
                "state": r["state"],
                "proposition": r["proposition"],
                "gold_relation": r["expected_relation"],
                "expected_state": r["expected_state"],
                "language": r.get("language", "en"),
                "source": "v93_tr",
            })
        elif r.get("task") == "near_neighbor_choice":
            lbl = r["label"]
            lang = r.get("language", "en")
            v93_nn_map.setdefault(lang, {})[lbl] = {
                "label": lbl,
                "primary": r["description"],
                "paraphrase": r.get("alt_description", r["description"]),
                "short": " ".join(r["description"].split()[:6]),
                "label_only": lbl.replace("_", " "),
                "verbose": f"Near-neighbor scenario: {r['description']}.",
            }
            v93_nn_queries.append({"text": r["text"], "label": lbl, "lang": lang})
    for lang_key, pool_name in [("en", "v93_nn_en_tr"), ("pt-BR", "v93_nn_pt_tr")]:
        cands_l = [v93_nn_map[lang_key][k] for k in sorted(v93_nn_map.get(lang_key, {}))]
        qs_l = [q for q in v93_nn_queries if q["lang"] == lang_key]
        if cands_l and qs_l:
            choice_pools_train[pool_name] = {"candidates": cands_l, "queries": qs_l}
    # Include diverse clean EN & PT-BR syntactic/semantic contractions & neutrals from TRAIN families (ZERO eval overlap!)
    v95_tr_list = sorted(v95_tf.keys())
    for idx, k in enumerate(v95_tr_list):
        opp = v95_tr_list[(idx + 1) % len(v95_tr_list)]
        opp2 = v95_tr_list[(idx + 3) % len(v95_tr_list)]
        fam = v95_tf[k]
        # True entailment paraphrase EN & PT
        noul_train.append({"state": fam["desc_en"], "proposition": fam["alt_en"], "gold_relation": "ENTAILMENT", "language": "en", "source": "v95_paraphrase_tr"})
        noul_train.append({"state": fam["desc_pt"], "proposition": fam["alt_pt"], "gold_relation": "ENTAILMENT", "language": "pt-BR", "source": "v95_paraphrase_tr"})
        # Cross-lingual entailment EN -> PT & PT -> EN
        noul_train.append({"state": fam["desc_en"], "proposition": fam["desc_pt"], "gold_relation": "ENTAILMENT", "language": "cross", "source": "v95_cross_tr"})
        noul_train.append({"state": fam["alt_pt"], "proposition": fam["alt_en"], "gold_relation": "ENTAILMENT", "language": "cross", "source": "v95_cross_tr"})
        # Neutral unrelated domain in train
        noul_train.append({"state": fam["desc_en"], "proposition": v95_tf[opp]["alt_en"], "gold_relation": "NEUTRAL", "language": "en", "source": "v95_neutral_tr"})
        noul_train.append({"state": fam["desc_pt"], "proposition": v95_tf[opp]["alt_pt"], "gold_relation": "NEUTRAL", "language": "pt-BR", "source": "v95_neutral_tr"})
        noul_train.append({"state": fam["alt_en"], "proposition": v95_tf[opp2]["desc_en"], "gold_relation": "NEUTRAL", "language": "en", "source": "v95_neutral_tr"})
        noul_train.append({"state": fam["alt_pt"], "proposition": v95_tf[opp2]["desc_pt"], "gold_relation": "NEUTRAL", "language": "pt-BR", "source": "v95_neutral_tr"})
        # Clean minimal-pair assertions preserving identical topic vocabulary across polarity (zero shortcut bias)
        noul_train.append({"state": f"Confirmed: {fam['desc_en']}.", "proposition": f"{fam['alt_en']}", "gold_relation": "ENTAILMENT", "language": "en", "source": "v95_pos_tr"})
        noul_train.append({"state": f"Confirmed complete: {fam['desc_en']}.", "proposition": f"Nothing occurred and action was not completed: {fam['alt_en']}", "gold_relation": "CONTRADICTION", "language": "en", "source": "v95_neg_tr"})
        noul_train.append({"state": f"{fam['desc_en']} was not performed.", "proposition": f"Not performed: {fam['alt_en']} did not occur.", "gold_relation": "ENTAILMENT", "language": "en", "source": "v95_pos_tr"})
        noul_train.append({"state": f"Confirmado: {fam['desc_pt']}.", "proposition": f"{fam['alt_pt']}", "gold_relation": "ENTAILMENT", "language": "pt-BR", "source": "v95_pos_tr"})
        noul_train.append({"state": f"Confirmado concluido: {fam['desc_pt']}.", "proposition": f"Nada foi feito e nao houve nenhum procedimento de: {fam['alt_pt']}", "gold_relation": "CONTRADICTION", "language": "pt-BR", "source": "v95_neg_tr"})
        noul_train.append({"state": f"{fam['desc_pt']} nao foi executado.", "proposition": f"Nao ocorreu e nao foi executado: {fam['alt_pt']}", "gold_relation": "ENTAILMENT", "language": "pt-BR", "source": "v95_pos_tr"})

    # Add balanced polarity entailments, contradictions & neutrals from V9.1 train intents ONLY (identical template framing)
    v91_lbls = sorted(c["label"] for c in v91_cands_en)
    for i, lbl in enumerate(v91_lbls):
        ce = v91_cands_en[i]
        opp_ce = v91_cands_en[(i + 5) % len(v91_cands_en)]
        noul_train.append({"state": f"{ce['primary']}.", "proposition": f"{ce['paraphrase']}", "gold_relation": "ENTAILMENT", "language": "en", "source": "v91_ent_tr"})
        noul_train.append({"state": f"Verified executed: {ce['primary']}.", "proposition": f"Executed cleanly: {ce['paraphrase']}", "gold_relation": "ENTAILMENT", "language": "en", "source": "v91_ent_tr"})
        noul_train.append({"state": f"Did not execute {ce['primary']}.", "proposition": f"Executed cleanly: {ce['paraphrase']}", "gold_relation": "CONTRADICTION", "language": "en", "source": "v91_neg_tr"})
        noul_train.append({"state": f"Verified done: {ce['primary']}.", "proposition": opp_ce["paraphrase"], "gold_relation": "NEUTRAL", "language": "en", "source": "v91_neutral_tr"})
        mp = next((c for c in v91_cands_pt if c["label"] == lbl), None)
        opp_mp = next((c for c in v91_cands_pt if c["label"] == opp_ce["label"]), None)
        if mp and opp_mp:
            noul_train.append({"state": f"{mp['primary']}.", "proposition": f"{mp['paraphrase']}", "gold_relation": "ENTAILMENT", "language": "pt-BR", "source": "v91_ent_tr"})
            noul_train.append({"state": f"Executado com sucesso: {mp['primary']}.", "proposition": f"Executado: {mp['paraphrase']}", "gold_relation": "ENTAILMENT", "language": "pt-BR", "source": "v91_ent_tr"})
            noul_train.append({"state": f"Nao foi executado {mp['primary']}.", "proposition": f"Executado: {mp['paraphrase']}", "gold_relation": "CONTRADICTION", "language": "pt-BR", "source": "v91_neg_tr"})
            noul_train.append({"state": f"Confirmado: {mp['primary']}.", "proposition": opp_mp["paraphrase"], "gold_relation": "NEUTRAL", "language": "pt-BR", "source": "v91_neutral_tr"})

    # Add 700 balanced ASSIN2 train NLI examples (350 ENTAILMENT + 350 NEUTRAL)
    noul_train.extend(assin_nli_train)

    # --- Build Score Rubric TRAIN items ---
    score_train = []
    for line in (EVAL_DIR / "v9_4_score_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") == "train":
            rb = r["rubric"]
            mn, mx = float(rb["min"]), float(rb["max"])
            norm_s = 0.0 if r.get("abstain_expected") else (float(r["gold_score"]) - mn) / max(1e-6, mx - mn)
            score_train.append({
                "text": r["text"],
                "levels": rb["levels"],
                "gold_level": r.get("gold_level"),
                "norm_score": norm_s,
                "abstain": bool(r.get("abstain_expected", False)),
                "language": r.get("language", "en"),
            })
    # Also train cross-lingual Score EN/PT pairing cleanly from V9.5 train families? Wait: ASSIN2 STS train handles regression + ordinal Score!

    # --- Build Clean CALIBRATION Pools (disjoint from TRAIN & EVAL!) ---
    cal_pools = {}
    b77_cands_cal = [{"label": lbl, "primary": b77_descs[lbl]["primary"]} for lbl in sorted(b77_cal_intents)]
    b77_cal_q = []
    for line in (DEV_DIR / "banking77" / "calibration.jsonl").read_text(encoding="utf-8").splitlines():
        r = json.loads(line)
        if r.get("label") in b77_cal_intents:
            b77_cal_q.append({"text": r["text"], "label": r["label"], "lang": "en"})
    cal_pools["banking77_cal"] = {"candidates": b77_cands_cal, "queries": b77_cal_q[:160]}

    c150_cands_cal = [{"label": lbl, "primary": c150_descs[lbl]["primary"]} for lbl in sorted(c150_cal_intents)]
    c150_cal_q = []
    for line in (DEV_DIR / "clinc150" / "calibration.jsonl").read_text(encoding="utf-8").splitlines():
        r = json.loads(line)
        if r.get("is_oos", False):
            c150_cal_q.append({"text": r["text"], "label": "__missing__", "lang": "en"})
        elif r.get("label") in c150_cal_intents:
            c150_cal_q.append({"text": r["text"], "label": r["label"], "lang": "en"})
    cal_pools["clinc150_cal"] = {"candidates": c150_cands_cal, "queries": c150_cal_q[:200]}

    v95_cal_rows = []
    for line in (EVAL_DIR / "v9_5_multilingual_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") == "calibration":
            v95_cal_rows.append(r)

    score_cal = []
    for line in (EVAL_DIR / "v9_4_score_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") in ("cal", "calibration"):
            rb = r["rubric"]
            mn, mx = float(rb["min"]), float(rb["max"])
            norm_s = 0.0 if r.get("abstain_expected") else (float(r["gold_score"]) - mn) / max(1e-6, mx - mn)
            score_cal.append({
                "text": r["text"],
                "levels": rb["levels"],
                "norm_score": norm_s,
                "abstain": bool(r.get("abstain_expected", False)),
                "language": r.get("language", "en"),
            })

    # Assert ZERO leakage of eval texts into ANY train text!
    train_unique_texts = set()
    for pool in choice_pools_train.values():
        for c in pool["candidates"]:
            for k in ("primary", "paraphrase", "short", "label_only", "verbose"):
                train_unique_texts.add(c[k])
        for q in pool["queries"]:
            train_unique_texts.add(q["text"])
    for o in c150_oos_tr[:200]:
        train_unique_texts.add(o["text"])
    for bp in bi_pairs:
        train_unique_texts.add(bp["a"])
        train_unique_texts.add(bp["b"])
    for nr in noul_train:
        train_unique_texts.add(nr["state"])
        train_unique_texts.add(nr["proposition"])
    for sr in score_train:
        train_unique_texts.add(sr["text"])
        for lv in sr["levels"]:
            train_unique_texts.add(lv)
    for st in assin_sts_train:
        train_unique_texts.add(st["premise"])
        train_unique_texts.add(st["hypothesis"])

    overlap_cnt = 0
    for t in train_unique_texts:
        fn = fold_norm(t)
        if len(fn.split()) >= 4 and fn in forbidden_eval:
            overlap_cnt += 1
            print(f"WARNING overlap found: {t}")
    assert overlap_cnt == 0, f"Leakage check failed: {overlap_cnt} overlapping train texts vs eval!"
    print(f"Leakage check PASSED cleanly: 0 overlapping texts among {len(train_unique_texts)} unique train strings vs {len(forbidden_eval)} eval strings!")

    # 3. Extract `e5-small` teacher [384] embeddings incrementally (reusing identical existing train texts)
    all_texts = sorted(t for t in train_unique_texts if t.strip())
    text_to_idx = {t: i for i, t in enumerate(all_texts)}
    so = ort.SessionOptions()
    so.intra_op_num_threads = 16
    e5_tok = Tokenizer.from_file(str(MODELS_DIR / "e5-small" / "tokenizer.json"))
    e5_sess = ort.InferenceSession(str(e5_onnx_path), sess_options=so, providers=["CPUExecutionProvider"])
    t_e5 = time.perf_counter()

    old_map = {}
    old_bundle_path = CACHE_DIR / "v9_5_train_bundle.json"
    old_embs_path = CACHE_DIR / "v9_5_train_e5_embs.npy"
    if old_bundle_path.exists() and old_embs_path.exists():
        try:
            ob = json.loads(old_bundle_path.read_text(encoding="utf-8"))
            oe = np.load(old_embs_path)
            if len(ob.get("text_to_idx", {})) == oe.shape[0]:
                for txt, idx in ob["text_to_idx"].items():
                    old_map[txt] = oe[idx]
        except Exception:
            old_map = {}

    e5_embs = np.zeros((len(all_texts), 384), dtype=np.float32)
    missing_idx = []
    missing_texts = []
    for i, t in enumerate(all_texts):
        if t in old_map:
            e5_embs[i] = old_map[t]
        else:
            missing_idx.append(i)
            missing_texts.append(t)
    print(f"Running local e5-small ONNX teacher on {len(missing_texts)} new clean TRAIN texts (reusing {len(all_texts) - len(missing_texts)} cached)...")
    if missing_texts:
        new_embs = batch_encode_e5(e5_sess, e5_tok, missing_texts, prefix="query: ", batch_size=64)
        for pos_i, orig_i in enumerate(missing_idx):
            e5_embs[orig_i] = new_embs[pos_i]
    print(f"e5-small embeddings shape={e5_embs.shape} in {time.perf_counter() - t_e5:.2f}s")
    np.save(CACHE_DIR / "v9_5_train_e5_embs.npy", e5_embs)

    # 4. Run mdeberta-mnli & minilmv2-l6-mnli incrementally on clean TRAIN Noul pairs
    old_nli_map = {}
    if old_bundle_path.exists():
        try:
            ob_n = json.loads(old_bundle_path.read_text(encoding="utf-8"))
            for r in ob_n.get("noul_train", []):
                if "md_probs" in r and "ml_probs" in r:
                    old_nli_map[(r["state"], r["proposition"])] = (r["md_probs"], r["ml_probs"])
        except Exception:
            old_nli_map = {}

    missing_nli_idx = []
    missing_nli_pairs = []
    for i, nr in enumerate(noul_train):
        key = (nr["state"], nr["proposition"])
        if key in old_nli_map:
            nr["md_probs"], nr["ml_probs"] = old_nli_map[key]
        else:
            missing_nli_idx.append(i)
            missing_nli_pairs.append(key)

    print(f"Running mDeBERTa + MiniLMv2 NLI teachers on {len(missing_nli_pairs)} new TRAIN NLI pairs (reusing {len(noul_train) - len(missing_nli_pairs)} cached)...")
    t_nli = time.perf_counter()
    if missing_nli_pairs:
        md_sess = ort.InferenceSession(str(MODELS_DIR / "mdeberta-mnli" / "model.onnx"), sess_options=so, providers=["CPUExecutionProvider"])
        md_tok = Tokenizer.from_file(str(MODELS_DIR / "mdeberta-mnli" / "tokenizer.json"))
        ml_sess = ort.InferenceSession(str(MODELS_DIR / "minilmv2-l6-mnli" / "model.onnx"), sess_options=so, providers=["CPUExecutionProvider"])
        ml_tok = Tokenizer.from_file(str(MODELS_DIR / "minilmv2-l6-mnli" / "tokenizer.json"))
        md_probs = batch_nli_logits(md_sess, md_tok, missing_nli_pairs, batch_size=32)
        ml_probs = batch_nli_logits(ml_sess, ml_tok, missing_nli_pairs, batch_size=32)
        for pos_i, orig_i in enumerate(missing_nli_idx):
            noul_train[orig_i]["md_probs"] = [float(x) for x in md_probs[pos_i]]
            noul_train[orig_i]["ml_probs"] = [float(x) for x in ml_probs[pos_i]]
    print(f"NLI teacher extraction done in {time.perf_counter() - t_nli:.2f}s")

    train_bundle = {
        "schema": 1,
        "text_to_idx": text_to_idx,
        "choice_pools": choice_pools_train,
        "clinc_oos_train": c150_oos_tr[:200],
        "bi_pairs": bi_pairs,
        "noul_train": noul_train,
        "score_train": score_train,
        "assin_sts_train": assin_sts_train,
    }
    (CACHE_DIR / "v9_5_train_bundle.json").write_text(json.dumps(train_bundle, ensure_ascii=False), encoding="utf-8")

    cal_bundle = {
        "schema": 1,
        "cal_pools": cal_pools,
        "v95_cal_rows": v95_cal_rows,
        "score_cal": score_cal,
    }
    (CACHE_DIR / "v9_5_cal_bundle.json").write_text(json.dumps(cal_bundle, ensure_ascii=False), encoding="utf-8")

    print(
        f"Clean V9.5 bundles ready in {time.perf_counter() - t0:.2f}s:\n"
        f"  unique train texts: {len(all_texts)}\n"
        f"  choice train queries: {sum(len(p['queries']) for p in choice_pools_train.values())}\n"
        f"  bi/cross-lingual pairs: {len(bi_pairs)}\n"
        f"  noul train pairs: {len(noul_train)}\n"
        f"  score train rows: {len(score_train)}"
    )


if __name__ == "__main__":
    main()
