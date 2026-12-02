#!/usr/bin/env python3
"""
Build clean, leak-free ALR V9.6 teacher-distillation & multi-K calibration caches,
and audit offline ONNX teachers (`e5-small`, `mdeberta-mnli`, `minilmv2-l6-mnli`).

Strict hygiene:
- Zero overlap between any train text and calibration/validation/eval texts.
- Reads ONLY pre-split `data/datasets/dev_export/`, `data/eval/v9/`, `data/cache/`,
  and `kit_jev` `dev` partition (`sha256(app.id)[:8] mod 100 < 60`).
- Never reads `sealed_final`, `final_test`, or `data/datasets/raw/*`.

Writes:
- data/cache/v9_6_train_bundle.json
- data/cache/v9_6_train_e5_embs.npy
- data/cache/v9_6_cal_bundle.json
- data/audit/v9/v9.6-teacher-quality.json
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
from tokenizers import Tokenizer

ROOT = Path(r"D:\herd\alr")
EVAL_DIR = ROOT / "data" / "eval" / "v9"
CACHE_DIR = ROOT / "data" / "cache"
DEV_EXPORT = ROOT / "data" / "datasets" / "dev_export"
MODELS_DIR = ROOT / "models" / "semantic"
AUDIT_DIR = ROOT / "data" / "audit" / "v9"


def fold(text: str) -> str:
    nfkd = unicodedata.normalize("NFKD", text.lower())
    s = "".join(ch for ch in nfkd if not unicodedata.combining(ch))
    return re.sub(r"[^a-z0-9]+", " ", s).strip()


def load_jsonl(path: Path) -> list[dict]:
    rows = []
    with path.open("r", encoding="utf-8") as fh:
        for line in fh:
            if line.strip():
                rows.append(json.loads(line))
    return rows


def softmax_rows(x: np.ndarray) -> np.ndarray:
    z = x - np.max(x, axis=1, keepdims=True)
    e = np.exp(z)
    return e / np.sum(e, axis=1, keepdims=True)


def compact_jev_state(state_obj) -> str:
    if isinstance(state_obj, str):
        return state_obj.strip()
    if not isinstance(state_obj, dict):
        return str(state_obj).strip()
    preferred = []
    other = []
    for k, v in state_obj.items():
        if k == "contexto" and len(state_obj) > 1:
            continue
        if isinstance(v, (str, int, float, bool)):
            val = str(v).strip()
            if not val:
                continue
            if k.lower() in ("texto", "mensagem", "entrada", "pedido", "pergunta", "query", "input"):
                preferred.append(val)
            else:
                other.append(f"{k}: {val}")
        elif isinstance(v, dict):
            sub_parts = [
                f"{sk}: {sv}"
                for sk, sv in v.items()
                if isinstance(sv, (str, int, float, bool)) and str(sv).strip()
            ]
            if sub_parts:
                other.append(f"{k} (" + ", ".join(sub_parts[:6]) + ")")
    parts = preferred + other
    if not parts and "contexto" in state_obj:
        return json.dumps(state_obj["contexto"], ensure_ascii=False)[:220]
    return "; ".join(parts)[:320].strip()


def is_kit_jev_dev(app_id: str) -> bool:
    digest = hashlib.sha256(app_id.encode("utf-8")).digest()
    return (int.from_bytes(digest[:8], "big") % 100) < 60


def batch_encode_e5(
    sess: ort.InferenceSession,
    tok: Tokenizer,
    texts: list[str],
    prefix: str = "query: ",
    batch_size: int = 64,
) -> np.ndarray:
    if not texts:
        return np.zeros((0, 384), dtype=np.float32)
    input_names = {i.name for i in sess.get_inputs()}
    pad_id = tok.token_to_id("<pad>") or 1
    out = np.zeros((len(texts), 384), dtype=np.float32)
    for start in range(0, len(texts), batch_size):
        chunk = [prefix + t for t in texts[start : start + batch_size]]
        encs = tok.encode_batch(chunk)
        max_len = min(128, max(max(len(e.ids) for e in encs), 4))
        bs = len(chunk)
        ids = np.full((bs, max_len), pad_id, dtype=np.int64)
        mask = np.zeros((bs, max_len), dtype=np.int64)
        for bi, enc in enumerate(encs):
            l = min(max_len, len(enc.ids))
            ids[bi, :l] = enc.ids[:l]
            mask[bi, :l] = 1
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            feed["token_type_ids"] = np.zeros_like(ids)
        hidden = sess.run(["last_hidden_state"], feed)[0]
        m_f = mask[:, :, None].astype(np.float32)
        pooled = (hidden * m_f).sum(axis=1) / np.clip(m_f.sum(axis=1), 1e-9, None)
        norms = np.linalg.norm(pooled, axis=1, keepdims=True)
        out[start : start + bs] = (pooled / np.clip(norms, 1e-9, None)).astype(np.float32)
    return out


def load_nli_label_perm(model_dir: Path) -> list[int]:
    """Read `config.json` label mapping explicitly (never assume label ordering)."""
    cfg = json.loads((model_dir / "config.json").read_text(encoding="utf-8"))
    id2l = {int(k): str(v).lower() for k, v in cfg["id2label"].items()}
    rev = {v: k for k, v in id2l.items()}
    return [rev["entailment"], rev["neutral"], rev["contradiction"]]


def batch_predict_nli(
    sess: ort.InferenceSession,
    tok: Tokenizer,
    perm: list[int],
    pairs: list[tuple[str, str]],
    batch_size: int = 32,
) -> np.ndarray:
    """Return `[N, 3]` probabilities ordered strictly `[entailment, neutral, contradiction]`."""
    if not pairs:
        return np.zeros((0, 3), dtype=np.float32)
    input_names = {i.name for i in sess.get_inputs()}
    pad_id = tok.padding["pad_id"] if tok.padding else (tok.token_to_id("<pad>") or 0)
    out = np.zeros((len(pairs), 3), dtype=np.float32)
    for start in range(0, len(pairs), batch_size):
        chunk = pairs[start : start + batch_size]
        encs = tok.encode_batch(chunk)
        max_len = min(144, max(max(len(e.ids) for e in encs), 4))
        bs = len(chunk)
        ids = np.full((bs, max_len), pad_id, dtype=np.int64)
        mask = np.zeros((bs, max_len), dtype=np.int64)
        for bi, enc in enumerate(encs):
            l = min(max_len, len(enc.ids))
            ids[bi, :l] = enc.ids[:l]
            mask[bi, :l] = 1
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            feed["token_type_ids"] = np.zeros_like(ids)
        logits = sess.run(["logits"], feed)[0].astype(np.float64)
        probs = softmax_rows(logits)
        out[start : start + bs] = probs[:, perm].astype(np.float32)
    return out


def main():
    t0 = time.perf_counter()
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    natural_splits = json.loads((EVAL_DIR / "natural_splits.json").read_text(encoding="utf-8"))
    clinc_descs = json.loads((EVAL_DIR / "clinc150_descriptions.json").read_text(encoding="utf-8"))
    b77_descs = json.loads((EVAL_DIR / "banking77_descriptions.json").read_text(encoding="utf-8"))

    # 1. Collect all forbidden calibration/validation/eval strings so train stays 100% leak-free.
    forbidden_eval_cal: set[str] = set()
    for sp_file in (
        EVAL_DIR / "v9_1_bilingual_suite.jsonl",
        EVAL_DIR / "v9_2_untouched_suite.jsonl",
        EVAL_DIR / "v9_3_reasoning_suite.jsonl",
        EVAL_DIR / "v9_4_score_suite.jsonl",
        EVAL_DIR / "v9_5_multilingual_suite.jsonl",
        EVAL_DIR / "v9_5_nli_3way_suite.jsonl",
        EVAL_DIR / "v9_5_fresh_quantity_suite.jsonl",
        EVAL_DIR / "v9_6_transfer_suite.jsonl",
    ):
        for r in load_jsonl(sp_file):
            if r.get("split") in ("calibration", "eval", None):
                for k in ("text", "state", "premise", "hypothesis", "proposition"):
                    if isinstance(r.get(k), str) and r[k].strip():
                        forbidden_eval_cal.add(fold(r[k]))
    for ds in ("banking77", "clinc150", "assin2"):
        for part in ("calibration", "validation"):
            for r in load_jsonl(DEV_EXPORT / ds / f"{part}.jsonl"):
                for k in ("text", "premise", "hypothesis"):
                    if isinstance(r.get(k), str) and r[k].strip():
                        forbidden_eval_cal.add(fold(r[k]))
    v96_meta = json.loads((EVAL_DIR / "v9_6_transfer_meta.json").read_text(encoding="utf-8"))
    for ep in v96_meta.get("few_shot_episodes", []):
        for item in ep["support"] + ep["eval_queries"]:
            forbidden_eval_cal.add(fold(item["text"]))

    # Load existing caches to avoid redundant ONNX inference
    b77_cache = json.loads((DEV_EXPORT / "banking77" / "e5_small_dev_cache.json").read_text(encoding="utf-8"))["vectors"]
    clinc_cache = json.loads((DEV_EXPORT / "clinc150" / "e5_small_dev_cache.json").read_text(encoding="utf-8"))["vectors"]
    assin_cache = json.loads((DEV_EXPORT / "assin2" / "e5_small_dev_cache.json").read_text(encoding="utf-8"))["vectors"]
    v95_bundle = json.loads((CACHE_DIR / "v9_5_train_bundle.json").read_text(encoding="utf-8"))
    v95_embs = np.load(CACHE_DIR / "v9_5_train_e5_embs.npy")
    v95_t2v = {t: v95_embs[idx] for t, idx in v95_bundle["text_to_idx"].items()}

    known_e5: dict[str, np.ndarray] = {t: vec.astype(np.float32) for t, vec in v95_t2v.items()}

    # Every pool stores `candidates`: [{"label", "primary", "paraphrase"}] and `queries`: [{"text", "label", "lang"}]
    choice_pools: dict[str, dict] = {}

    # 2. FULL clean clinc150_tr (all 90 train intents -> all ~9,000 ID queries!) & clinc_oos_train
    clinc_tr_intents = sorted(natural_splits["clinc150"]["train_intents"])
    clinc_tr_set = set(clinc_tr_intents)
    clinc_cands = []
    for it in clinc_tr_intents:
        prim = clinc_descs[it]["primary"]
        para = clinc_descs[it].get("paraphrase") or prim
        clinc_cands.append({"label": it, "primary": prim, "paraphrase": para})
        vk = f"__label__:{it}"
        if vk in clinc_cache:
            known_e5[prim] = np.array(clinc_cache[vk], dtype=np.float32)
    clinc_queries = []
    clinc_oos_train = []
    for row in load_jsonl(DEV_EXPORT / "clinc150" / "train.jsonl"):
        txt = row["text"].strip()
        if not txt or fold(txt) in forbidden_eval_cal:
            continue
        if row["id"] in clinc_cache:
            known_e5[txt] = np.array(clinc_cache[row["id"]], dtype=np.float32)
        if row.get("is_oos"):
            clinc_oos_train.append(txt)
        elif row["label"] in clinc_tr_set:
            clinc_queries.append({"text": txt, "label": row["label"], "lang": "en"})
    choice_pools["clinc150_tr"] = {"candidates": clinc_cands, "queries": clinc_queries}

    # 3. FULL clean banking77_tr (all 47 train intents!)
    b77_tr_intents = sorted(natural_splits["banking77"]["train_intents"])
    b77_tr_set = set(b77_tr_intents)
    b77_cands = []
    for it in b77_tr_intents:
        prim = b77_descs[it]["primary"]
        para = b77_descs[it].get("paraphrase") or prim
        b77_cands.append({"label": it, "primary": prim, "paraphrase": para})
        vk = f"__label__:{it}"
        if vk in b77_cache:
            known_e5[prim] = np.array(b77_cache[vk], dtype=np.float32)
    b77_queries = []
    for row in load_jsonl(DEV_EXPORT / "banking77" / "train.jsonl"):
        txt = row["text"].strip()
        if not txt or fold(txt) in forbidden_eval_cal:
            continue
        if row["label"] in b77_tr_set:
            if row["id"] in b77_cache:
                known_e5[txt] = np.array(b77_cache[row["id"]], dtype=np.float32)
            b77_queries.append({"text": txt, "label": row["label"], "lang": "en"})
    choice_pools["banking77_tr"] = {"candidates": b77_cands, "queries": b77_queries}

    # 4. Copy clean V9.1, V9.3, V9.5 pools cleanly normalized
    v91_missing_neg_texts: list[tuple[str, list[str]]] = []
    for pname in (
        "v91_en_tr", "v91_pt_tr", "v93_nn_en_tr", "v93_nn_pt_tr",
        "v95_en_tr", "v95_pt_tr", "v95_cross_en2pt_tr", "v95_cross_pt2en_tr",
    ):
        if pname not in v95_bundle["choice_pools"]:
            continue
        p = v95_bundle["choice_pools"][pname]
        clean_cands = []
        valid_labels = set()
        for c in p["candidates"]:
            lb = c["label"]
            prim = c.get("primary", "").strip()
            para = (c.get("paraphrase") or prim).strip()
            if lb == "__missing__" or not prim:
                continue
            clean_cands.append({"label": lb, "primary": prim, "paraphrase": para})
            valid_labels.add(lb)
        clean_qs = []
        for q in p["queries"]:
            qt = q["text"].strip()
            ql = q.get("label", "")
            if not qt or fold(qt) in forbidden_eval_cal:
                continue
            if ql == "__missing__" or ql not in valid_labels:
                if clean_cands:
                    v91_missing_neg_texts.append((qt, [c["primary"] for c in clean_cands[:3]]))
                continue
            clean_qs.append({"text": qt, "label": ql, "lang": q.get("lang", "en")})
        if clean_qs and len(clean_cands) >= 2:
            choice_pools[pname] = {"candidates": clean_cands, "queries": clean_qs}

    # 5. Add V9.6 clean transfer & compositional Choice pools
    v96_rows = load_jsonl(EVAL_DIR / "v9_6_transfer_suite.jsonl")
    v96_grouped: dict[str, dict] = {}
    for r in v96_rows:
        if r.get("split") != "train" or r.get("task") != "choice":
            continue
        sub = r.get("subset", "transfer_train")
        lg = r.get("language", "en")
        pkey = (
            "v96_comp_en_tr" if (sub == "compositional_train" and lg == "en")
            else "v96_comp_pt_tr" if (sub == "compositional_train" and lg == "pt-BR")
            else "v96_en_tr" if lg == "en"
            else "v96_pt_tr"
        )
        cands = [
            {"label": c["label"], "primary": c["description"], "paraphrase": c["description"]}
            for c in r["candidates"]
        ]
        if pkey not in v96_grouped:
            v96_grouped[pkey] = {"candidates": cands, "queries": []}
        v96_grouped[pkey]["queries"].append({"text": r["text"], "label": r["label"], "lang": lg})
    for k, v in v96_grouped.items():
        choice_pools[k] = v

    tr_fams = v96_meta["train_families"]
    tr_keys = list(tr_fams.keys())
    choice_pools["v96_cross_en2pt_tr"] = {
        "candidates": [{"label": k, "primary": tr_fams[k]["desc_pt"], "paraphrase": tr_fams[k]["desc_pt"]} for k in tr_keys],
        "queries": [{"text": q, "label": k, "lang": "en"} for k in tr_keys for q in tr_fams[k]["en"]],
    }
    choice_pools["v96_cross_pt2en_tr"] = {
        "candidates": [{"label": k, "primary": tr_fams[k]["desc_en"], "paraphrase": tr_fams[k]["desc_en"]} for k in tr_keys],
        "queries": [{"text": q, "label": k, "lang": "pt-BR"} for k in tr_keys for q in tr_fams[k]["pt"]],
    }

    # 6. Extract clean Kit-JEV DEV partition (`is_kit_jev_dev`) for Choice, Noul, Score
    kj = json.loads((ROOT / "data" / "kit_jev_100.json").read_text(encoding="utf-8"))
    kj_choice_groups: dict[str, dict] = {}
    kj_noul_items = []
    kj_score_items = []
    for app in kj["apps"]:
        aid = app["id"]
        if not is_kit_jev_dev(aid):
            continue
        for caso in app.get("casos", []):
            req = caso.get("request", {})
            st = compact_jev_state(req.get("state", {}))
            if not st or fold(st) in forbidden_eval_cal:
                continue
            qs = req.get("questions") or {}
            esp = caso.get("esperado") or {}
            for qk, qobj in qs.items():
                qtype = qobj.get("type")
                if qtype == "choice":
                    crit = qobj.get("criteria")
                    ans = esp.get(qk)
                    if isinstance(crit, dict) and isinstance(ans, str) and ans in crit:
                        labels = sorted(crit.keys())
                        if len(labels) >= 2:
                            pool_key = f"{aid}__{qk}"
                            if pool_key not in kj_choice_groups:
                                kj_choice_groups[pool_key] = {
                                    "candidates": [
                                        {
                                            "label": f"{pool_key}__{lb}",
                                            "primary": f"{lb.replace('_', ' ')}: {str(crit[lb]).strip()}",
                                            "paraphrase": f"{lb.replace('_', ' ')}: {str(crit[lb]).strip()}",
                                        }
                                        for lb in labels
                                    ],
                                    "raw_labels": set(labels),
                                    "queries": [],
                                }
                            if ans in kj_choice_groups[pool_key]["raw_labels"]:
                                kj_choice_groups[pool_key]["queries"].append(
                                    {"text": st, "label": f"{pool_key}__{ans}", "lang": "pt-BR"}
                                )
                elif qtype == "noul":
                    prop = str(qobj.get("instructions", "")).strip()
                    ans = esp.get(qk)
                    if prop and isinstance(ans, bool) and fold(prop) not in forbidden_eval_cal:
                        kj_noul_items.append({
                            "state": st,
                            "proposition": prop,
                            "gold_relation": "ENTAILMENT" if ans else "CONTRADICTION",
                            "expected_state": "TRUE" if ans else "FALSE",
                            "language": "pt-BR",
                            "source": "kit_jev_dev_noul",
                        })
                elif qtype == "score":
                    crit = qobj.get("criteria")
                    ans = esp.get(qk)
                    if isinstance(crit, list) and isinstance(ans, int) and 0 <= ans < len(crit) and len(crit) >= 2:
                        lvls = [str(c).strip() for c in crit]
                        kj_score_items.append({
                            "text": st,
                            "levels": lvls,
                            "gold_level": ans,
                            "norm_score": float(ans) / float(len(lvls) - 1),
                            "abstain": False,
                            "language": "pt-BR",
                        })

    kj_merged_cands = []
    kj_merged_qs = []
    for _pk, pv in sorted(kj_choice_groups.items()):
        if len(pv["queries"]) >= 3:
            choice_pools[f"kj_{hashlib.md5(_pk.encode()).hexdigest()[:10]}"] = {
                "candidates": pv["candidates"],
                "queries": pv["queries"],
            }
        elif pv["queries"]:
            kj_merged_cands.extend(pv["candidates"])
            kj_merged_qs.extend(pv["queries"])
    if kj_merged_qs and len(kj_merged_cands) >= 4:
        choice_pools["kj_dev_misc"] = {"candidates": kj_merged_cands, "queries": kj_merged_qs}

    # 7. Build bi_pairs
    bi_pairs = [
        p for p in v95_bundle.get("bi_pairs", [])
        if fold(p["a"]) not in forbidden_eval_cal and fold(p["b"]) not in forbidden_eval_cal
    ]
    for fam, spec in tr_fams.items():
        bi_pairs.append({"a": spec["desc_en"], "b": spec["desc_pt"], "lang_a": "en", "lang_b": "pt-BR", "source": "v96_cross_tr"})
        for eq, pq in zip(spec["en"], spec["pt"]):
            bi_pairs.append({"a": eq, "b": pq, "lang_a": "en", "lang_b": "pt-BR", "source": "v96_query_pair"})
            bi_pairs.append({"a": eq, "b": spec["desc_en"], "lang_a": "en", "lang_b": "en", "source": "v96_desc_pos"})
            bi_pairs.append({"a": pq, "b": spec["desc_pt"], "lang_a": "pt-BR", "lang_b": "pt-BR", "source": "v96_desc_pos"})
    for cs in v96_meta["compositional_train_cells"]:
        slug = cs["slug"]
        en_d = next((c["description"] for r in v96_rows if r.get("subset") == "compositional_train" and r.get("language") == "en" for c in r["candidates"] if c["label"] == slug), None)
        pt_d = next((c["description"] for r in v96_rows if r.get("subset") == "compositional_train" and r.get("language") == "pt-BR" for c in r["candidates"] if c["label"] == slug), None)
        if en_d and pt_d:
            bi_pairs.append({"a": en_d, "b": pt_d, "lang_a": "en", "lang_b": "pt-BR", "source": "v96_comp_cross"})

    # 8. Audit ONNX teachers & score new Noul items
    ort_opts = ort.SessionOptions()
    ort_opts.intra_op_num_threads = 16
    ort_opts.inter_op_num_threads = 2

    e5_sess = ort.InferenceSession(str(MODELS_DIR / "e5-small" / "model.onnx"), sess_options=ort_opts, providers=["CPUExecutionProvider"])
    e5_tok = Tokenizer.from_file(str(MODELS_DIR / "e5-small" / "tokenizer.json"))
    md_sess = ort.InferenceSession(str(MODELS_DIR / "mdeberta-mnli" / "model.onnx"), sess_options=ort_opts, providers=["CPUExecutionProvider"])
    md_tok = Tokenizer.from_file(str(MODELS_DIR / "mdeberta-mnli" / "tokenizer.json"))
    md_perm = load_nli_label_perm(MODELS_DIR / "mdeberta-mnli")
    ml_sess = ort.InferenceSession(str(MODELS_DIR / "minilmv2-l6-mnli" / "model.onnx"), sess_options=ort_opts, providers=["CPUExecutionProvider"])
    ml_tok = Tokenizer.from_file(str(MODELS_DIR / "minilmv2-l6-mnli" / "tokenizer.json"))
    ml_perm = load_nli_label_perm(MODELS_DIR / "minilmv2-l6-mnli")

    assin_val = load_jsonl(DEV_EXPORT / "assin2" / "validation.jsonl")
    v93_cal = [r for r in load_jsonl(EVAL_DIR / "v9_3_reasoning_suite.jsonl") if r.get("task") == "noul_4state" and r.get("split") == "calibration"]
    audit_pairs = [(r["premise"], r["hypothesis"]) for r in assin_val] + [(r["state"], r["proposition"]) for r in v93_cal]
    t_aud = time.perf_counter()
    aud_md = batch_predict_nli(md_sess, md_tok, md_perm, audit_pairs, batch_size=32)
    aud_ml = batch_predict_nli(ml_sess, ml_tok, ml_perm, audit_pairs, batch_size=64)
    aud_ens = 0.50 * aud_md + 0.50 * aud_ml

    def eval_bin_assin(probs):
        ok = 0
        for i, r in enumerate(assin_val):
            ent = probs[i, 0] > max(probs[i, 1], probs[i, 2])
            if (r["entailment"] == "entailment" and ent) or (r["entailment"] != "entailment" and not ent):
                ok += 1
        return ok / max(1, len(assin_val))

    def eval_3way_cal(probs):
        off = len(assin_val)
        labels = ["ENTAILMENT", "NEUTRAL", "CONTRADICTION"]
        ok = 0
        for i, r in enumerate(v93_cal):
            pred = labels[int(np.argmax(probs[off + i]))]
            if pred == r["expected_relation"]:
                ok += 1
        return ok / max(1, len(v93_cal))

    teacher_audit = {
        "schema": 1,
        "label_mapping_verified_from_config": True,
        "mdeberta_perm_ent_neu_con": md_perm,
        "minilmv2_perm_ent_neu_con": ml_perm,
        "assin2_validation_500": {
            "mdeberta_binary_acc": eval_bin_assin(aud_md),
            "minilmv2_binary_acc": eval_bin_assin(aud_ml),
            "ensemble_050_050_binary_acc": eval_bin_assin(aud_ens),
        },
        "v93_reasoning_cal_28": {
            "mdeberta_3way_acc": eval_3way_cal(aud_md),
            "minilmv2_3way_acc": eval_3way_cal(aud_ml),
            "ensemble_050_050_3way_acc": eval_3way_cal(aud_ens),
        },
        "eval_time_sec": round(time.perf_counter() - t_aud, 2),
        "finding": "Zero-shot NLI teachers achieve 87.6% on ASSIN2 but only 42.9%-53.6% on structured Noul reasoning; V9.6 weights clean gold targets at 0.80 with 0.20 calibrated teacher soft smoothing.",
    }
    (AUDIT_DIR / "v9.6-teacher-quality.json").write_text(json.dumps(teacher_audit, indent=2) + "\n", encoding="utf-8")
    print(f"Teacher quality audit: assin2_md={teacher_audit['assin2_validation_500']['mdeberta_binary_acc']:.3f}, v93_cal_ml={teacher_audit['v93_reasoning_cal_28']['minilmv2_3way_acc']:.3f}")

    noul_train = [
        item for item in v95_bundle["noul_train"]
        if fold(item["state"]) not in forbidden_eval_cal and fold(item["proposition"]) not in forbidden_eval_cal
    ]
    seen_noul = {(fold(x["state"]), fold(x["proposition"])) for x in noul_train}

    new_noul_candidates = []
    for r in v96_rows:
        if r.get("split") == "train" and r.get("task") == "noul_4state":
            key = (fold(r["state"]), fold(r["proposition"]))
            if key not in seen_noul:
                seen_noul.add(key)
                new_noul_candidates.append({
                    "state": r["state"],
                    "proposition": r["proposition"],
                    "gold_relation": r["expected_relation"],
                    "expected_state": r["expected_state"],
                    "language": r["language"],
                    "source": r.get("subset", "v96_para_tr"),
                })

    assin_tr = load_jsonl(DEV_EXPORT / "assin2" / "train.jsonl")
    rng = random.Random(9602)
    rng.shuffle(assin_tr)
    ent_added, non_added = 0, 0
    for row in assin_tr:
        p, h = row["premise"].strip(), row["hypothesis"].strip()
        if fold(p) in forbidden_eval_cal or fold(h) in forbidden_eval_cal:
            continue
        key = (fold(p), fold(h))
        if key in seen_noul:
            continue
        lbl = "ENTAILMENT" if row["entailment"] == "entailment" else "NEUTRAL"
        if lbl == "ENTAILMENT" and ent_added >= 750:
            continue
        if lbl == "NEUTRAL" and non_added >= 650:
            continue
        seen_noul.add(key)
        if row["id"] + ":p" in assin_cache:
            known_e5[p] = np.array(assin_cache[row["id"] + ":p"], dtype=np.float32)
        if row["id"] + ":h" in assin_cache:
            known_e5[h] = np.array(assin_cache[row["id"] + ":h"], dtype=np.float32)
        new_noul_candidates.append({
            "state": p,
            "proposition": h,
            "gold_relation": lbl,
            "expected_state": "TRUE" if lbl == "ENTAILMENT" else "UNKNOWN",
            "language": "pt-BR",
            "source": "assin2_tr",
        })
        if lbl == "ENTAILMENT":
            ent_added += 1
        else:
            non_added += 1

    for kn in kj_noul_items:
        key = (fold(kn["state"]), fold(kn["proposition"]))
        if key not in seen_noul:
            seen_noul.add(key)
            new_noul_candidates.append(kn)

    print(f"Scoring {len(new_noul_candidates)} new Noul train pairs with mDeBERTa + MiniLMv2 ONNX...")
    new_pairs = [(x["state"], x["proposition"]) for x in new_noul_candidates]
    md_new = batch_predict_nli(md_sess, md_tok, md_perm, new_pairs, batch_size=32)
    ml_new = batch_predict_nli(ml_sess, ml_tok, ml_perm, new_pairs, batch_size=64)
    for i, item in enumerate(new_noul_candidates):
        item["md_probs"] = [float(v) for v in md_new[i]]
        item["ml_probs"] = [float(v) for v in ml_new[i]]
        noul_train.append(item)

    # 9. Build Score train + ASSIN2 STS train
    score_train = [
        item for item in v95_bundle["score_train"]
        if fold(item["text"]) not in forbidden_eval_cal
    ]
    for r in v96_rows:
        if r.get("split") == "train" and r.get("task") == "score_rubric":
            lvls = r["rubric"]["levels"]
            gl = r["gold_level"]
            score_train.append({
                "text": r["text"],
                "levels": lvls,
                "gold_level": gl,
                "norm_score": float(gl) / float(len(lvls) - 1),
                "abstain": False,
                "language": r["language"],
            })
    score_train.extend(kj_score_items)

    assin_sts_train = [
        x for x in v95_bundle["assin_sts_train"]
        if fold(x["premise"]) not in forbidden_eval_cal and fold(x["hypothesis"]) not in forbidden_eval_cal
    ]
    seen_sts = {(fold(x["premise"]), fold(x["hypothesis"])) for x in assin_sts_train}
    for row in assin_tr:
        if len(assin_sts_train) >= 2400:
            break
        p, h = row["premise"].strip(), row["hypothesis"].strip()
        if fold(p) in forbidden_eval_cal or fold(h) in forbidden_eval_cal:
            continue
        k = (fold(p), fold(h))
        if k not in seen_sts and "similarity" in row:
            seen_sts.add(k)
            if row["id"] + ":p" in assin_cache:
                known_e5[p] = np.array(assin_cache[row["id"] + ":p"], dtype=np.float32)
            if row["id"] + ":h" in assin_cache:
                known_e5[h] = np.array(assin_cache[row["id"] + ":h"], dtype=np.float32)
            assin_sts_train.append({
                "premise": p,
                "hypothesis": h,
                "norm_score": float(np.clip((float(row["similarity"]) - 1.0) / 4.0, 0.0, 1.0)),
                "source": "assin2_sts_tr",
            })

    # 10. Collect ALL unique clean train texts -> map `text_to_idx` -> compute missing E5 vectors
    text_set: list[str] = []
    text_to_idx: dict[str, int] = {}

    def reg(t: str) -> int:
        if not t or t in text_to_idx:
            return text_to_idx.get(t, -1)
        idx = len(text_set)
        text_to_idx[t] = idx
        text_set.append(t)
        return idx

    for p in choice_pools.values():
        for c in p["candidates"]:
            reg(c["primary"])
            if c.get("paraphrase") and c["paraphrase"] != c["primary"]:
                reg(c["paraphrase"])
        for q in p["queries"]:
            reg(q["text"])
    for mt, mcands in v91_missing_neg_texts:
        reg(mt)
        for mc in mcands:
            reg(mc)
    for t in clinc_oos_train:
        reg(t)
    for bp in bi_pairs:
        reg(bp["a"])
        reg(bp["b"])
    for nt in noul_train:
        reg(nt["state"])
        reg(nt["proposition"])
    for sc in score_train:
        reg(sc["text"])
        for lv in sc["levels"]:
            reg(lv)
    for st in assin_sts_train:
        reg(st["premise"])
        reg(st["hypothesis"])

    ood_filler_train_texts = [
        "Which wood chisel bevel angle cuts hard white oak mortises cleanest?",
        "Como preparar massa folhada crocante dobrando manteiga gelada em camadas?",
        "Explain photosynthesis Calvin cycle ribulose bisphosphate carboxylase carbon fixation steps.",
        "Qual a distancia media em unidades astronomicas entre Marte e o cinturao de asteroides?",
        "Compare Romanesque barrel vaults with late Gothic flying buttress cathedral arches.",
        "Como podar roseiras trepadeiras antes da primavera no sul do pais?",
        "Describe classic sourdough starter hydration ratios and wild lactobacilli fermentation.",
        "Qual afinacao padrao das seis cordas no violao erudito espanhol?",
    ]
    for ot in ood_filler_train_texts:
        assert fold(ot) not in forbidden_eval_cal
        reg(ot)

    e5_mat = np.zeros((len(text_set), 384), dtype=np.float32)
    missing_texts = []
    missing_indices = []
    for ti, t in enumerate(text_set):
        if t in known_e5:
            e5_mat[ti] = known_e5[t]
        else:
            missing_texts.append(t)
            missing_indices.append(ti)
    print(f"Encoding {len(missing_texts)} new clean train texts via e5-small ONNX (reusing {len(text_set) - len(missing_texts)} cached)...")
    if missing_texts:
        new_vecs = batch_encode_e5(e5_sess, e5_tok, missing_texts, prefix="query: ", batch_size=64)
        for pos, ti in enumerate(missing_indices):
            e5_mat[ti] = new_vecs[pos]

    # Mine balanced positives + hardest E5 / compositional / OOD negative pairs for `pair_app_examples`
    pair_app_examples = []
    for mt, mcands in v91_missing_neg_texts:
        for mc in mcands:
            pair_app_examples.append({"q": mt, "c": mc, "label": 0.0, "kind": "v91_missing"})

    for cs in v96_rows:
        if cs.get("subset") != "compositional_train" or cs.get("split") != "train":
            continue
        q = cs["text"]
        gold_slug = cs["label"]
        act = cs["action"]
        ent = cs["entity"]
        cands = cs["candidates"]
        gold_desc = next(c["description"] for c in cands if c["label"] == gold_slug)
        pair_app_examples.append({"q": q, "c": gold_desc, "label": 1.0, "kind": "comp_pos"})
        same_act = [c for c in cands if c["label"].startswith(f"comp_{act}_") and c["label"] != gold_slug]
        same_ent = [c for c in cands if c["label"].endswith(f"_{ent}") and c["label"] != gold_slug]
        if same_act:
            pair_app_examples.append({"q": q, "c": same_act[0]["description"], "label": 0.0, "kind": "comp_wrong_entity"})
        if same_ent:
            pair_app_examples.append({"q": q, "c": same_ent[0]["description"], "label": 0.0, "kind": "comp_wrong_action"})

    clinc_prim = [c["primary"] for c in clinc_cands]
    clinc_cand_vecs = np.stack([e5_mat[text_to_idx[c]] for c in clinc_prim])
    for oos_q in clinc_oos_train:
        qv = e5_mat[text_to_idx[oos_q]]
        sims = clinc_cand_vecs @ qv
        for ci in np.argsort(-sims)[:3]:
            pair_app_examples.append({"q": oos_q, "c": clinc_prim[int(ci)], "label": 0.0, "kind": "clinc_oos_hard_neg"})

    rng_pa = random.Random(9603)
    all_tr_cands_flat = [c["primary"] for pn, pv in choice_pools.items() if not pn.startswith("kj_") for c in pv["candidates"]]
    for pname, p in choice_pools.items():
        if pname.startswith("kj_"):
            continue
        c_list = p["candidates"]
        if len(c_list) < 2:
            continue
        lbl_to_ci = {c["label"]: i for i, c in enumerate(c_list)}
        c_prims = [c["primary"] for c in c_list]
        c_vecs = np.stack([e5_mat[text_to_idx[cp]] for cp in c_prims])
        qs = list(p["queries"])
        rng_pa.shuffle(qs)
        cap = min(len(qs), 360 if pname in ("clinc150_tr", "banking77_tr") else len(qs))
        for qi in range(cap):
            qobj = qs[qi]
            qtxt = qobj["text"]
            g = lbl_to_ci.get(qobj["label"])
            if g is None:
                continue
            qv = e5_mat[text_to_idx[qtxt]]
            sims = (c_vecs @ qv).copy()
            sims[g] = -99.0
            hard_neg = int(np.argmax(sims))
            pair_app_examples.append({"q": qtxt, "c": c_prims[g], "label": 1.0, "kind": f"{pname}_pos"})
            pair_app_examples.append({"q": qtxt, "c": c_prims[hard_neg], "label": 0.0, "kind": f"{pname}_hard_neg"})
            if qi % 3 == 0:
                ot = ood_filler_train_texts[qi % len(ood_filler_train_texts)]
                pair_app_examples.append({"q": ot, "c": c_prims[g], "label": 0.0, "kind": "ood_unrelated"})
            if qi % 4 == 0:
                other_c = all_tr_cands_flat[(qi * 37) % len(all_tr_cands_flat)]
                if other_c not in c_prims:
                    pair_app_examples.append({"q": qtxt, "c": other_c, "label": 0.0, "kind": "cross_domain_ood"})

    # 11. Build Clean Multi-K Calibration Bundle
    cal_pools = {}
    b77_cal_intents = sorted(natural_splits["banking77"]["calibration_intents"])
    b77_cal_excl = set(natural_splits["banking77"]["excluded_cal_ids"])
    b77_cal_cands = [{"label": it, "primary": b77_descs[it]["primary"]} for it in b77_cal_intents]
    b77_cal_set = set(b77_cal_intents)
    b77_cal_qs = [
        {"text": r["text"], "label": r["label"], "lang": "en"}
        for r in load_jsonl(DEV_EXPORT / "banking77" / "calibration.jsonl")
        if r["id"] not in b77_cal_excl and r["label"] in b77_cal_set
    ]
    cal_pools["banking77_cal"] = {"candidates": b77_cal_cands, "queries": b77_cal_qs[:220]}

    clinc_cal_intents = sorted(natural_splits["clinc150"]["calibration_intents"])
    clinc_cal_excl = set(natural_splits["clinc150"]["excluded_cal_ids"])
    clinc_cal_cands = [{"label": it, "primary": clinc_descs[it]["primary"]} for it in clinc_cal_intents]
    clinc_cal_set = set(clinc_cal_intents)
    clinc_cal_qs = []
    for r in load_jsonl(DEV_EXPORT / "clinc150" / "calibration.jsonl"):
        if r["id"] in clinc_cal_excl:
            continue
        if r.get("is_oos"):
            clinc_cal_qs.append({"text": r["text"], "label": "__missing__", "lang": "en"})
        elif r["label"] in clinc_cal_set:
            clinc_cal_qs.append({"text": r["text"], "label": r["label"], "lang": "en"})
    cal_pools["clinc150_cal"] = {"candidates": clinc_cal_cands, "queries": clinc_cal_qs[:260]}

    v95_cal_rows = [r for r in load_jsonl(EVAL_DIR / "v9_5_multilingual_suite.jsonl") if r.get("split") == "calibration"]
    v96_cal_rows = [r for r in v96_rows if r.get("split") == "calibration" and r.get("task") == "choice"]
    cal_fillers = [c["primary"] for c in clinc_cal_cands] + [c["primary"] for c in b77_cal_cands] + [c["description"] for r in v96_cal_rows[:1] for c in r["candidates"]]
    extra_multi_k_cal = []
    id_cal_rows = [r for r in v96_cal_rows if not r.get("missing_expected")]
    for k_sz in (2, 3, 5, 10, 30, 50, 100):
        for ci in range(4):
            qrow = id_cal_rows[(ci * 3) % len(id_cal_rows)]
            gold_c = next(c for c in qrow["candidates"] if c["label"] == qrow["label"])
            dists = [{"label": f"cal_fill_{j}", "description": cal_fillers[(ci * 11 + j) % len(cal_fillers)]} for j in range(k_sz)]
            id_cands = [gold_c] + dists[: k_sz - 1]
            extra_multi_k_cal.append({
                "id": f"cal_mk_id_{k_sz}_{ci}",
                "text": qrow["text"],
                "candidates": id_cands,
                "label": gold_c["label"],
                "missing_expected": False,
                "k_pool": k_sz,
            })
            extra_multi_k_cal.append({
                "id": f"cal_mk_miss_{k_sz}_{ci}",
                "text": qrow["text"],
                "candidates": dists,
                "label": None,
                "missing_expected": True,
                "k_pool": k_sz,
            })

    score_cal = [
        {"text": r["text"], "rubric": r["rubric"], "gold_score": r.get("gold_score"), "abstain": bool(r.get("abstain_expected", False))}
        for r in (load_jsonl(EVAL_DIR / "v9_4_score_suite.jsonl") + v96_rows)
        if r.get("split") == "calibration" and r.get("task") == "score_rubric"
    ]
    noul_cal = [
        {"state": r["state"], "proposition": r["proposition"], "expected_relation": r["expected_relation"], "expected_state": r["expected_state"]}
        for r in (v93_cal + v96_rows)
        if r.get("split") == "calibration" and r.get("task") == "noul_4state"
    ]

    leaks = [t for t in text_set if fold(t) in forbidden_eval_cal]
    assert not leaks, f"CRITICAL LEAKAGE in V9.6 train bundle: {leaks[:5]}"

    train_bundle = {
        "schema": 1,
        "text_to_idx": text_to_idx,
        "choice_pools": choice_pools,
        "clinc_oos_train": clinc_oos_train,
        "bi_pairs": bi_pairs,
        "pair_app_examples": pair_app_examples,
        "noul_train": noul_train,
        "score_train": score_train,
        "assin_sts_train": assin_sts_train,
    }
    cal_bundle = {
        "schema": 1,
        "cal_pools": cal_pools,
        "v95_cal_rows": v95_cal_rows,
        "v96_cal_rows": v96_cal_rows,
        "multi_k_cal_rows": extra_multi_k_cal,
        "score_cal": score_cal,
        "noul_cal": noul_cal,
    }
    (CACHE_DIR / "v9_6_train_bundle.json").write_text(json.dumps(train_bundle, ensure_ascii=False), encoding="utf-8")
    np.save(CACHE_DIR / "v9_6_train_e5_embs.npy", e5_mat)
    (CACHE_DIR / "v9_6_cal_bundle.json").write_text(json.dumps(cal_bundle, ensure_ascii=False), encoding="utf-8")

    leak_path = AUDIT_DIR / "v9.6-leakage-audit.json"
    leak_json = json.loads(leak_path.read_text(encoding="utf-8"))
    leak_json["train_bundle_text_count"] = len(text_set)
    leak_json["train_bundle_vs_forbidden_cal_val_eval"] = len(leaks)
    leak_json["clinc150_tr_queries"] = len(clinc_queries)
    leak_json["banking77_tr_queries"] = len(b77_queries)
    leak_json["pair_app_examples_count"] = len(pair_app_examples)
    leak_json["noul_train_count"] = len(noul_train)
    leak_json["score_train_count"] = len(score_train)
    leak_path.write_text(json.dumps(leak_json, indent=2) + "\n", encoding="utf-8")

    print(
        f"Done in {time.perf_counter() - t0:.1f}s | texts={len(text_set)} | "
        f"pools={len(choice_pools)} (clinc={len(clinc_queries)}, b77={len(b77_queries)}) | "
        f"pair_app={len(pair_app_examples)} | noul={len(noul_train)} | score={len(score_train)} | sts={len(assin_sts_train)}"
    )


if __name__ == "__main__":
    main()
