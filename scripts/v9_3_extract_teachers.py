"""Extract ALR V9.3 multi-teacher NLI + E5-small supervision strictly on TRAIN splits.

Sources (strictly train-only):
  - banking77/train.jsonl (train_intents only)
  - clinc150/train.jsonl (train_intents only)
  - assin2/train.jsonl (strictly deduplicated against calibration + validation)
  - v9_1_bilingual_suite.jsonl (split == "train")
  - v9_2_untouched_suite.jsonl (split == "train")
  - v9_3_reasoning_suite.jsonl (split == "train")
  - kit_jev_100.json (`modelo == True` and `app_split == dev` only)

Models (verified `id2label` directly from config.json):
  - intfloat/multilingual-e5-small (`e5-small`)
  - MoritzLaurer/multilingual-MiniLMv2-L6-mnli-xnli (`minilmv2-l6-mnli`)
  - MoritzLaurer/mDeBERTa-v3-base-mnli-xnli (`mdeberta-mnli`)

Writes strictly to `data/datasets/dev_export/v9_3_cache/` + `v9_3_teacher_eval_summary.json` (read-only eval ref).
Never reads `final_test`, `sealed_final`, or `data/datasets/raw/`.
"""

from __future__ import annotations

import hashlib
import json
import random
import re
import time
import unicodedata
from pathlib import Path

import numpy as np
import onnxruntime as ort
from scipy.special import softmax
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[1]
DEV = ROOT / "data" / "datasets" / "dev_export"
V9 = ROOT / "data" / "eval" / "v9"
OUT_CACHE = DEV / "v9_3_cache"
V92_CACHE = DEV / "v9_2_cache"


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower().strip()) if not unicodedata.combining(c)
    )


def read_json(p: Path) -> dict:
    return json.loads(p.read_text(encoding="utf-8"))


def read_jsonl(p: Path) -> list[dict]:
    return [json.loads(l) for l in p.read_text(encoding="utf-8").splitlines() if l.strip()]


def kit_is_dev(app_id: str) -> bool:
    digest = hashlib.sha256(app_id.encode("utf-8")).digest()
    bucket = int.from_bytes(digest[:8], "big") % 100
    return bucket < 60


MSG_KEYS = (
    "texto",
    "mensagem",
    "mensagem_cliente",
    "texto_cliente",
    "message",
    "body",
    "descricao",
    "assunto",
    "query",
    "utterance",
    "input",
)


def extract_msg(v) -> str:
    if isinstance(v, str):
        return v.strip()
    if isinstance(v, dict):
        for k in MSG_KEYS:
            if isinstance(v.get(k), str) and v[k].strip():
                return v[k].strip()
        for sub in v.values():
            if isinstance(sub, dict):
                r = extract_msg(sub)
                if r:
                    return r
        parts = [str(x).strip() for x in v.values() if isinstance(x, str) and str(x).strip()]
        if parts:
            return ". ".join(parts)
    return ""


def load_e5():
    d = ROOT / "models" / "semantic" / "e5-small"
    opt = ort.SessionOptions()
    opt.intra_op_num_threads = 6
    sess = ort.InferenceSession(str(d / "model.onnx"), sess_options=opt, providers=["CPUExecutionProvider"])
    tok = Tokenizer.from_file(str(d / "tokenizer.json"))
    tok.enable_truncation(max_length=128)
    tok.enable_padding(pad_id=1, pad_token="<pad>")
    names = [i.name for i in sess.get_inputs()]
    return sess, tok, names


def encode_e5(sess, tok, names, texts: list[str], prefix: str, batch_size: int = 64) -> dict[str, np.ndarray]:
    uniq = list(dict.fromkeys(texts))
    vecs = []
    for i in range(0, len(uniq), batch_size):
        batch = [prefix + t for t in uniq[i : i + batch_size]]
        encs = tok.encode_batch(batch)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        hid = sess.run(None, ins)[0]
        pooled = (hid * mask[:, :, None]).sum(axis=1) / np.maximum(mask.sum(axis=1, keepdims=True), 1)
        pooled = pooled / np.maximum(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-9)
        vecs.append(pooled.astype(np.float32))
    mat = np.concatenate(vecs, axis=0) if vecs else np.zeros((0, 384), dtype=np.float32)
    return dict(zip(uniq, mat))


def load_nli(slug: str, max_len: int = 128):
    d = ROOT / "models" / "semantic" / slug
    cfg = read_json(d / "config.json")
    id2l = {int(k): v.lower() for k, v in cfg["id2label"].items()}
    order = [id2l[i] for i in range(len(id2l))]
    tok = Tokenizer.from_file(str(d / "tokenizer.json"))
    tok.enable_truncation(max_length=max_len)
    tok.enable_padding(pad_id=int(cfg.get("pad_token_id", 0)))
    opt = ort.SessionOptions()
    opt.intra_op_num_threads = 6
    sess = ort.InferenceSession(str(d / "model.onnx"), sess_options=opt, providers=["CPUExecutionProvider"])
    names = [i.name for i in sess.get_inputs()]
    return sess, tok, names, order


def infer_nli_batch(sess, tok, names, order, pairs: list[tuple[str, str]], batch_size: int = 32) -> list[list[float]]:
    ie, ic, ineu = order.index("entailment"), order.index("contradiction"), order.index("neutral")
    out: list[list[float]] = []
    for i in range(0, len(pairs), batch_size):
        encs = tok.encode_batch(pairs[i : i + batch_size])
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        logits = sess.run(None, ins)[0]
        probs = softmax(logits, axis=1)
        for p in probs:
            # Canonical V9.3 slot order: [p_entailment, p_contradiction, p_neutral]
            out.append([round(float(p[ie]), 5), round(float(p[ic]), 5), round(float(p[ineu]), 5)])
    return out


def main() -> None:
    t0 = time.perf_counter()
    OUT_CACHE.mkdir(parents=True, exist_ok=True)
    rng = random.Random(20260903)

    splits = read_json(V9 / "natural_splits.json")
    bank_descs = read_json(V9 / "banking77_descriptions.json")
    clinc_descs = read_json(V9 / "clinc150_descriptions.json")
    v91_meta = read_json(V9 / "v9_1_bilingual_meta.json")
    v92_meta = read_json(V9 / "v9_2_untouched_meta.json")
    v93_meta = read_json(V9 / "v9_3_reasoning_meta.json")

    v91_rows = read_jsonl(V9 / "v9_1_bilingual_suite.jsonl")
    v92_rows = read_jsonl(V9 / "v9_2_untouched_suite.jsonl")
    v93_rows = read_jsonl(V9 / "v9_3_reasoning_suite.jsonl")

    # 1. Extend teacher_init_128 from v9_2_cache with clean V9.3 train tokens (no leak!)
    e5_sess, e5_tok, e5_names = load_e5()
    v92_init = read_json(V92_CACHE / "v9_2_teacher_init_128.json")
    mean_384 = np.asarray(v92_init["mean_384"], dtype=np.float32)
    pca_basis = np.asarray(v92_init["pca_basis_128x384"], dtype=np.float32).reshape(128, 384)
    old_vocab = v92_init["vocab"]
    old_vecs = np.asarray(v92_init["vocab_vecs_128"], dtype=np.float32).reshape(len(old_vocab), 128)
    vocab_map = {w: old_vecs[i] for i, w in enumerate(old_vocab)}

    def proj128(v384: np.ndarray) -> np.ndarray:
        v = (v384 - mean_384) @ pca_basis.T
        nrm = float(np.linalg.norm(v))
        return (v / max(nrm, 1e-9)).astype(np.float32)

    # Collect new surface words purely from v9_3 train + v9_3 train_families + kit dev
    v93_train_texts: list[str] = []
    for r in v93_rows:
        if r["split"] == "train":
            for k in ("state", "proposition", "text", "description"):
                if r.get(k):
                    v93_train_texts.append(r[k])
    for fam in v93_meta["train_families"].values():
        for k in ("desc_en", "alt_en", "desc_pt", "alt_pt"):
            if fam.get(k):
                v93_train_texts.append(fam[k])
    kit = read_json(ROOT / "data" / "kit_jev_100.json")
    for app in kit.get("apps", []):
        if app.get("modelo") and kit_is_dev(app["id"]):
            for c in app.get("casos", []):
                msg = extract_msg(c["request"]["state"])
                if msg:
                    v93_train_texts.append(msg)
                for q in c["request"]["questions"].values():
                    if q.get("type") == "noul" and isinstance(q.get("instructions"), str):
                        v93_train_texts.append(q["instructions"])

    new_surfs: dict[str, str] = {}
    for txt in v93_train_texts:
        for m in re.finditer(r"[a-zA-ZáàâãéêíóôõúüçÁÀÂÃÉÊÍÓÔÕÚÜÇ0-9]+", txt):
            raw_w = m.group(0).lower()
            fld = fold_text(raw_w)
            if len(fld) >= 2 and fld not in vocab_map and fld.isascii() and fld.isalnum():
                new_surfs.setdefault(fld, raw_w)
    if new_surfs:
        keys = sorted(new_surfs.keys())
        e5_new = encode_e5(e5_sess, e5_tok, e5_names, [new_surfs[k] for k in keys], prefix="passage: ")
        for k in keys:
            vocab_map[k] = proj128(e5_new[new_surfs[k]])
    sorted_vocab = sorted(vocab_map.keys())
    flat_vecs = np.concatenate([vocab_map[k] for k in sorted_vocab], axis=0).tolist()
    init_out = {
        "schema": 3,
        "model_id": v92_init.get("model_id", "e5-small"),
        "balanced_pca_explained_var": v92_init.get("balanced_pca_explained_var", 0.0),
        "raw_dim": 384,
        "pca_dim": 128,
        "added_v93_train_tokens": len(new_surfs),
        "vocab": sorted_vocab,
        "vocab_vecs_128": [round(float(x), 5) for x in flat_vecs],
    }
    (OUT_CACHE / "v9_3_teacher_init_128.json").write_text(json.dumps(init_out), encoding="utf-8")
    print(f"Wrote v9_3_teacher_init_128.json: vocab={len(sorted_vocab)} (+{len(new_surfs)} V9.3 train tokens)")

    # 2. Construct CLEAN relation training pairs strictly from TRAIN splits ONLY
    # Record entries as dict: (source, lang, premise, hypothesis, gold_rel_or_none, gold_4state_or_none, weight)
    train_pairs: list[dict] = []

    # 2a. Curated V9.3 reasoning train split (exact 3-way & 4-state supervision!)
    for r in v93_rows:
        if r["split"] == "train" and r["task"] == "noul_4state":
            train_pairs.append(
                {
                    "source": "v93_noul_train",
                    "lang": r["language"],
                    "premise": r["state"],
                    "hypothesis": r["proposition"],
                    "gold_relation": r["expected_relation"],
                    "gold_4state": r["expected_state"],
                    "is_hard_gold": True,
                }
            )

    # 2b. Clean ASSIN2 train (strictly disjoint from cal + val)
    assin_deny = set()
    for path in (DEV / "assin2" / "calibration.jsonl", DEV / "assin2" / "validation.jsonl"):
        for r in read_jsonl(path):
            assin_deny.add(fold_text(r["premise"]))
            assin_deny.add(fold_text(r["hypothesis"]))
    assin_tr = [
        r
        for r in read_jsonl(DEV / "assin2" / "train.jsonl")
        if fold_text(r["premise"]) not in assin_deny and fold_text(r["hypothesis"]) not in assin_deny
    ]
    assin_neg_pool = [r["hypothesis"] for r in assin_tr if r["entailment"] != "entailment"]
    for idx, r in enumerate(assin_tr):
        gold_rel = "ENTAILMENT" if r["entailment"] == "entailment" else None
        train_pairs.append(
            {
                "source": "assin2_train_clean",
                "lang": "pt-BR",
                "premise": r["premise"],
                "hypothesis": r["hypothesis"],
                "gold_relation": gold_rel,  # if None, NLI teachers distinguish NEUTRAL vs CONTRADICTION!
                "gold_4state": "TRUE" if gold_rel == "ENTAILMENT" else None,
                "is_hard_gold": gold_rel == "ENTAILMENT",
            }
        )
        if r["entailment"] == "entailment" and idx % 3 == 0 and assin_neg_pool:
            neg_h = assin_neg_pool[(idx * 7 + 13) % len(assin_neg_pool)]
            train_pairs.append(
                {
                    "source": "assin2_train_crossneg",
                    "lang": "pt-BR",
                    "premise": r["premise"],
                    "hypothesis": neg_h,
                    "gold_relation": "NEUTRAL",
                    "gold_4state": "UNKNOWN",
                    "is_hard_gold": False,
                }
            )

    # 2c. V9.1 & V9.2 & V9.3 Choice train families -> positive & hard negative pairs
    all_choice_tr = [
        (r, v91_meta["train_families"]) for r in v91_rows if r["split"] == "train"
    ] + [
        (r, v92_meta["train_families"]) for r in v92_rows if r["split"] == "train"
    ] + [
        (r, v93_meta["train_families"]) for r in v93_rows if r["split"] == "train" and r["task"] == "near_neighbor_choice"
    ]
    for idx, (r, fams) in enumerate(all_choice_tr):
        lang = r["language"]
        lbl = r["label"]
        if lbl in fams:
            desc = fams[lbl]["desc_en"] if lang == "en" else fams[lbl]["desc_pt"]
            train_pairs.append(
                {
                    "source": "bilingual_choice_train",
                    "lang": lang,
                    "premise": r["text"],
                    "hypothesis": desc,
                    "gold_relation": "ENTAILMENT",
                    "gold_4state": "TRUE",
                    "is_hard_gold": True,
                }
            )
            neg_keys = [k for k in sorted(fams.keys()) if k != lbl]
            if neg_keys:
                nk = neg_keys[(idx * 5 + 3) % len(neg_keys)]
                ndesc = fams[nk]["desc_en"] if lang == "en" else fams[nk]["desc_pt"]
                train_pairs.append(
                    {
                        "source": "bilingual_choice_train_neg",
                        "lang": lang,
                        "premise": r["text"],
                        "hypothesis": ndesc,
                        "gold_relation": None,
                        "gold_4state": None,
                        "is_hard_gold": False,
                    }
                )
        else:
            # Missing-candidate / trap train query paired against train families
            keys = sorted(fams.keys())
            if keys:
                nk = keys[idx % len(keys)]
                ndesc = fams[nk]["desc_en"] if lang == "en" else fams[nk]["desc_pt"]
                train_pairs.append(
                    {
                        "source": "bilingual_choice_train_miss",
                        "lang": lang,
                        "premise": r["text"],
                        "hypothesis": ndesc,
                        "gold_relation": None,
                        "gold_4state": None,
                        "is_hard_gold": False,
                    }
                )

    # 2d. Banking77 & CLINC150 TRAIN intents only (sampled cleanly for semantic breadth)
    b_tr_set = set(splits["banking77"]["train_intents"])
    b_seen = {}
    b_tr_list = sorted(b_tr_set)
    for r in read_jsonl(DEV / "banking77" / "train.jsonl"):
        lbl = r["label"]
        if lbl not in b_tr_set or b_seen.get(lbl, 0) >= 8:
            continue
        b_seen[lbl] = b_seen.get(lbl, 0) + 1
        train_pairs.append(
            {
                "source": "b77_train",
                "lang": "en",
                "premise": r["text"],
                "hypothesis": bank_descs[lbl]["primary"],
                "gold_relation": "ENTAILMENT",
                "gold_4state": "TRUE",
                "is_hard_gold": True,
            }
        )
        neg_lbl = b_tr_list[(b_tr_list.index(lbl) + b_seen[lbl] * 7) % len(b_tr_list)]
        if neg_lbl != lbl:
            train_pairs.append(
                {
                    "source": "b77_train_neg",
                    "lang": "en",
                    "premise": r["text"],
                    "hypothesis": bank_descs[neg_lbl]["primary"],
                    "gold_relation": "NEUTRAL",
                    "gold_4state": "UNKNOWN",
                    "is_hard_gold": False,
                }
            )

    c_tr_set = set(splits["clinc150"]["train_intents"])
    c_seen = {}
    c_tr_list = sorted(c_tr_set)
    for r in read_jsonl(DEV / "clinc150" / "train.jsonl"):
        if r.get("is_oos"):
            continue
        lbl = r["label"]
        if lbl not in c_tr_set or c_seen.get(lbl, 0) >= 4:
            continue
        c_seen[lbl] = c_seen.get(lbl, 0) + 1
        train_pairs.append(
            {
                "source": "clinc_train",
                "lang": "en",
                "premise": r["text"],
                "hypothesis": clinc_descs[lbl]["primary"],
                "gold_relation": "ENTAILMENT",
                "gold_4state": "TRUE",
                "is_hard_gold": True,
            }
        )
        neg_lbl = c_tr_list[(c_tr_list.index(lbl) + c_seen[lbl] * 11) % len(c_tr_list)]
        if neg_lbl != lbl:
            train_pairs.append(
                {
                    "source": "clinc_train_neg",
                    "lang": "en",
                    "premise": r["text"],
                    "hypothesis": clinc_descs[neg_lbl]["primary"],
                    "gold_relation": "NEUTRAL",
                    "gold_4state": "UNKNOWN",
                    "is_hard_gold": False,
                }
            )

    # Deduplicate by (premise, hypothesis)
    dedup = {}
    for item in train_pairs:
        key = (item["premise"], item["hypothesis"])
        if key not in dedup or item["is_hard_gold"]:
            dedup[key] = item
    pairs_list = list(dedup.values())
    rng.shuffle(pairs_list)
    # Keep ~3,800 rich balanced pairs so mDeBERTa annotation finishes fast (~90s)
    if len(pairs_list) > 3800:
        # Prioritize keeping all V9.3 Noul + Choice + ASSIN2 clean pairs + balanced sample of B77/CLINC
        prio = [x for x in pairs_list if not x["source"].startswith(("b77_", "clinc_"))]
        rest = [x for x in pairs_list if x["source"].startswith(("b77_", "clinc_"))]
        need = max(0, 3800 - len(prio))
        pairs_list = prio + rest[:need]

    print(f"Annotating {len(pairs_list)} clean train pairs with e5-small + MiniLMv2 + mDeBERTa-v3...")
    p_texts = [x["premise"] for x in pairs_list]
    h_texts = [x["hypothesis"] for x in pairs_list]
    q_e5 = encode_e5(e5_sess, e5_tok, e5_names, p_texts, prefix="query: ")
    h_e5 = encode_e5(e5_sess, e5_tok, e5_names, h_texts, prefix="passage: ")
    pair_tuples = list(zip(p_texts, h_texts))

    mini_sess, mini_tok, mini_names, mini_ord = load_nli("minilmv2-l6-mnli", max_len=112)
    mini_probs = infer_nli_batch(mini_sess, mini_tok, mini_names, mini_ord, pair_tuples, batch_size=32)

    mdeb_sess, mdeb_tok, mdeb_names, mdeb_ord = load_nli("mdeberta-mnli", max_len=112)
    mdeb_probs = infer_nli_batch(mdeb_sess, mdeb_tok, mdeb_names, mdeb_ord, pair_tuples, batch_size=32)

    annotated_records = []
    for item, mp, dp in zip(pairs_list, mini_probs, mdeb_probs):
        cos = float(np.dot(q_e5[item["premise"]], h_e5[item["hypothesis"]]))
        # Multi-teacher fusion (D4): trust mDeBERTa weighted 0.72 + MiniLMv2 0.28,
        # guarded by E5 topicality floor to neutralize isolated off-topic PT false entailments.
        pe_raw = 0.72 * dp[0] + 0.28 * mp[0]
        pc_raw = 0.72 * dp[1] + 0.28 * mp[1]
        pn_raw = 0.72 * dp[2] + 0.28 * mp[2]
        if cos < 0.68 and pe_raw > 0.65 and item["gold_relation"] != "ENTAILMENT":
            # Disjoint topics should shift mass from bogus entailment to neutral!
            shift = pe_raw * 0.75
            pe_raw -= shift
            pn_raw += shift
        s = max(pe_raw + pc_raw + pn_raw, 1e-9)
        d4 = [round(pe_raw / s, 5), round(pc_raw / s, 5), round(pn_raw / s, 5)]

        # Blend exact gold relation target where known cleanly on reasoning/train pairs
        rel = item["gold_relation"]
        if rel == "ENTAILMENT":
            target = [0.90, 0.03, 0.07] if item["source"].startswith("v93") else [0.82 * 0.6 + 0.4 * d4[0], 0.4 * d4[1] + 0.03, 0.4 * d4[2] + 0.07]
        elif rel == "CONTRADICTION":
            target = [0.03, 0.90, 0.07]
        elif rel == "NEUTRAL":
            target = [0.05, 0.07, 0.88] if item["source"].startswith("v93") else [0.06, 0.15, 0.79]
        else:
            target = d4

        # Derive clean inferred hard label for reporting / distillation metrics
        best_i = int(np.argmax(target))
        inferred_rel = ("ENTAILMENT", "CONTRADICTION", "NEUTRAL")[best_i]

        annotated_records.append(
            {
                "source": item["source"],
                "lang": item["lang"],
                "premise": item["premise"],
                "hypothesis": item["hypothesis"],
                "e5_cos": round(cos, 5),
                "minilmv2_ecN": mp,
                "mdeberta_ecN": dp,
                "d4_multi_teacher_ecN": d4,
                "target_ecN": [round(float(x), 5) for x in np.asarray(target) / np.sum(target)],
                "gold_relation": rel,
                "gold_4state": item["gold_4state"],
                "distill_relation": rel or inferred_rel,
            }
        )

    rel_out = {
        "schema": 1,
        "generated_at": f"unix:{int(time.time())}",
        "total_pairs": len(annotated_records),
        "elapsed_seconds": round(time.perf_counter() - t0, 2),
        "teacher_models": {
            "e5": "models/semantic/e5-small",
            "minilm": "models/semantic/minilmv2-l6-mnli (0=E,1=N,2=C -> canonical [E,C,N])",
            "mdeberta": "models/semantic/mdeberta-mnli (0=E,1=N,2=C -> canonical [E,C,N])",
        },
        "records": annotated_records,
    }
    (OUT_CACHE / "v9_3_relation_train.json").write_text(json.dumps(rel_out), encoding="utf-8")

    # 3. Also compute read-only NLI teacher ceilings on `v9_3_reasoning_suite` `eval` (zero leakage!)
    eval_noul = [r for r in v93_rows if r["split"] == "eval" and r["task"] == "noul_4state"]
    ev_pairs = [(r["state"], r["proposition"]) for r in eval_noul]
    ev_mini = infer_nli_batch(mini_sess, mini_tok, mini_names, mini_ord, ev_pairs, batch_size=32)
    ev_mdeb = infer_nli_batch(mdeb_sess, mdeb_tok, mdeb_names, mdeb_ord, ev_pairs, batch_size=32)

    def summarize_3way(preds_list):
        ok_3 = 0
        ok_en = 0
        tot_en = 0
        ok_pt = 0
        tot_pt = 0
        for row, p in zip(eval_noul, preds_list):
            pred_rel = ("ENTAILMENT", "CONTRADICTION", "NEUTRAL")[int(np.argmax(p))]
            hit = pred_rel == row["expected_relation"]
            ok_3 += int(hit)
            if row["language"] == "en":
                tot_en += 1
                ok_en += int(hit)
            else:
                tot_pt += 1
                ok_pt += int(hit)
        return {
            "total": len(eval_noul),
            "relation_acc_3way": ok_3 / max(1, len(eval_noul)),
            "en_3way": ok_en / max(1, tot_en),
            "pt_3way": ok_pt / max(1, tot_pt),
        }

    teacher_eval = {
        "schema": 1,
        "eval_split": "v9_3_reasoning_suite/eval (78 unseen Noul propositions)",
        "minilmv2_l6_mnli": summarize_3way(ev_mini),
        "mdeberta_mnli": summarize_3way(ev_mdeb),
    }
    (OUT_CACHE / "v9_3_teacher_eval_summary.json").write_text(json.dumps(teacher_eval, indent=2), encoding="utf-8")
    print("V9.3 multi-teacher extraction complete:", json.dumps(teacher_eval, indent=2))


if __name__ == "__main__":
    main()
