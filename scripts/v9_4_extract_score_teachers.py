"""Evaluate local ONNX teachers on rubric scoring (`cal` + `Kit-JEV cal`) and extract
distillation targets strictly from TRAIN / CAL-UNLABELED sources (never touching `eval`,
`validation`, `final_test`, or `sealed_final`).

Outputs:
  - data/audit/v9/v9.4-score-teacher-quality.json
  - data/datasets/dev_export/v9_4_cache/v9_4_score_teachers.json
"""

from __future__ import annotations

import hashlib
import json
import math
import os
import time
import unicodedata
from pathlib import Path

import numpy as np
import onnxruntime as ort
from scipy.special import softmax
from scipy.stats import kendalltau, spearmanr
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[1]
OUT_QUALITY = ROOT / "data" / "audit" / "v9" / "v9.4-score-teacher-quality.json"
OUT_CACHE = ROOT / "data" / "datasets" / "dev_export" / "v9_4_cache" / "v9_4_score_teachers.json"


def read_json(p: Path):
    return json.loads(p.read_text(encoding="utf-8"))


def read_jsonl(p: Path) -> list[dict]:
    return [json.loads(l) for l in p.read_text(encoding="utf-8").splitlines() if l.strip()]


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower().strip()) if not unicodedata.combining(c)
    )


def kit_partition(app_id: str) -> str:
    d = hashlib.sha256(f"alr-v9-kit-partition:{app_id}".encode("utf-8")).digest()
    b = int.from_bytes(d[:8], "big") % 100
    if b < 40:
        return "calibration"
    if b < 70:
        return "validation"
    return "sealed_final"


def load_e5(slug: str = "e5-small"):
    d = ROOT / "models" / "semantic" / slug
    opt = ort.SessionOptions()
    opt.intra_op_num_threads = 6
    sess = ort.InferenceSession(str(d / "model.onnx"), sess_options=opt, providers=["CPUExecutionProvider"])
    tok = Tokenizer.from_file(str(d / "tokenizer.json"))
    tok.enable_truncation(max_length=160)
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


def load_nli(slug: str, max_len: int = 160):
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
            out.append([float(p[ie]), float(p[ic]), float(p[ineu])])
    return out


def level_strings(rubric_levels: list) -> list[str]:
    out = []
    for lv in rubric_levels:
        if isinstance(lv, str):
            out.append(lv)
        else:
            out.append(str(lv.get("description") or lv.get("text") or lv.get("label") or ""))
    return out


def probs_to_metrics(prob_rows: list[list[float]], gold_levels: list[int], num_levels_list: list[int]) -> dict:
    preds_cont = []
    preds_lvl = []
    golds_norm = []
    preds_norm = []
    exact = 0
    within1 = 0
    for probs, gl, nl in zip(prob_rows, gold_levels, num_levels_list):
        el = sum(i * p for i, p in enumerate(probs))
        pl = max(range(len(probs)), key=lambda i: probs[i])
        preds_cont.append(el)
        preds_lvl.append(pl)
        golds_norm.append(gl / max(1, nl - 1))
        preds_norm.append(el / max(1, nl - 1))
        if abs(el - gl) < 0.5:
            exact += 1
        if abs(el - gl) <= 1.0 + 1e-9:
            within1 += 1
    n = max(1, len(gold_levels))
    mae = sum(abs(p - g) for p, g in zip(preds_cont, gold_levels)) / n
    rmse = math.sqrt(sum((p - g) ** 2 for p, g in zip(preds_cont, gold_levels)) / n)
    norm_mae = sum(abs(p - g) for p, g in zip(preds_norm, golds_norm)) / n
    sp = float(spearmanr(preds_cont, gold_levels).statistic or 0.0) if len(gold_levels) >= 3 else 0.0
    kt = float(kendalltau(preds_cont, gold_levels).statistic or 0.0) if len(gold_levels) >= 3 else 0.0
    if math.isnan(sp):
        sp = 0.0
    if math.isnan(kt):
        kt = 0.0
    return {
        "rows": len(gold_levels),
        "mae_levels": round(mae, 5),
        "rmse_levels": round(rmse, 5),
        "norm_mae": round(norm_mae, 5),
        "exact": round(exact / n, 5),
        "within_one": round(within1 / n, 5),
        "spearman": round(sp, 5),
        "kendall": round(kt, 5),
    }


def extract_msg_from_state(v) -> str:
    if isinstance(v, str):
        return v.strip()
    if isinstance(v, dict):
        for k in ("texto", "mensagem", "mensagem_cliente", "texto_cliente", "message", "body", "descricao", "query", "input"):
            if isinstance(v.get(k), str) and v[k].strip():
                return v[k].strip()
        parts = [f"{k}: {val}" for k, val in v.items() if isinstance(val, (str, int, float))]
        return "; ".join(parts)
    return str(v)


def score_dataset_with_teachers(
    items: list[dict],
    e5_bundle,
    minilm_bundle,
    mdeb_bundle,
) -> tuple[dict, list[dict]]:
    # Collect unique queries & rubric level strings
    queries = [it["query"] for it in items]
    passages = [lv for it in items for lv in it["levels"]]

    t0 = time.perf_counter()
    q_vecs = encode_e5(*e5_bundle, queries, "query: ")
    p_vecs = encode_e5(*e5_bundle, passages, "passage: ")
    t_e5 = time.perf_counter() - t0

    nli_pairs = []
    for it in items:
        for lv in it["levels"]:
            hyp = f"This item matches the rubric criterion: {lv}"
            nli_pairs.append((it["query"], hyp))

    t1 = time.perf_counter()
    minilm_raw = infer_nli_batch(*minilm_bundle, nli_pairs)
    t_minilm = time.perf_counter() - t1

    t2 = time.perf_counter()
    mdeb_raw = infer_nli_batch(*mdeb_bundle, nli_pairs)
    t_mdeb = time.perf_counter() - t2

    e5_probs_rows = []
    minilm_probs_rows = []
    mdeb_probs_rows = []
    d4_probs_rows = []
    out_records = []

    cursor = 0
    for it in items:
        k = len(it["levels"])
        qv = q_vecs[it["query"]]
        sims = np.array([float(np.dot(qv, p_vecs[lv])) for lv in it["levels"]], dtype=np.float64)
        p_e5 = softmax((sims - sims.max()) / 0.04).tolist()

        ml_slice = minilm_raw[cursor : cursor + k]
        md_slice = mdeb_raw[cursor : cursor + k]
        cursor += k

        ml_scores = np.array([p[0] - 0.85 * p[1] for p in ml_slice], dtype=np.float64)
        md_scores = np.array([p[0] - 0.85 * p[1] for p in md_slice], dtype=np.float64)
        p_ml = softmax(ml_scores / 0.30).tolist()
        p_md = softmax(md_scores / 0.30).tolist()
        # Local multi-teacher ensemble emphasizing NLI discrimination + E5 topicality
        p_d4 = [round(0.45 * md + 0.30 * ml + 0.25 * e5, 6) for md, ml, e5 in zip(p_md, p_ml, p_e5)]
        s_d4 = sum(p_d4) or 1.0
        p_d4 = [round(x / s_d4, 6) for x in p_d4]

        e5_probs_rows.append(p_e5)
        minilm_probs_rows.append(p_ml)
        mdeb_probs_rows.append(p_md)
        d4_probs_rows.append(p_d4)

        out_records.append(
            {
                "id": it["id"],
                "source": it["source"],
                "language": it["language"],
                "text": it["query"],
                "rubric": it["rubric"],
                "levels": it["levels"],
                "gold_level": it.get("gold_level"),
                "gold_score": it.get("gold_score"),
                "e5_probs": [round(x, 6) for x in p_e5],
                "minilm_probs": [round(x, 6) for x in p_ml],
                "mdeberta_probs": [round(x, 6) for x in p_md],
                "d4_probs": p_d4,
            }
        )

    gold_lvls = [it["gold_level"] for it in items if it.get("gold_level") is not None]
    n_lvls = [len(it["levels"]) for it in items if it.get("gold_level") is not None]
    labeled_idx = [i for i, it in enumerate(items) if it.get("gold_level") is not None]

    metrics = {
        "e5_small": probs_to_metrics([e5_probs_rows[i] for i in labeled_idx], gold_lvls, n_lvls),
        "minilmv2_l6_mnli": probs_to_metrics([minilm_probs_rows[i] for i in labeled_idx], gold_lvls, n_lvls),
        "mdeberta_mnli": probs_to_metrics([mdeb_probs_rows[i] for i in labeled_idx], gold_lvls, n_lvls),
        "d4_multi_teacher": probs_to_metrics([d4_probs_rows[i] for i in labeled_idx], gold_lvls, n_lvls),
        "timing_ms_per_item": {
            "e5_small": round(1000.0 * t_e5 / max(1, len(items)), 3),
            "minilmv2_l6_mnli": round(1000.0 * t_minilm / max(1, len(items)), 3),
            "mdeberta_mnli": round(1000.0 * t_mdeb / max(1, len(items)), 3),
        },
    }
    return metrics, out_records


def main() -> None:
    OUT_QUALITY.parent.mkdir(parents=True, exist_ok=True)
    OUT_CACHE.parent.mkdir(parents=True, exist_ok=True)

    e5 = load_e5("e5-small")
    minilm = load_nli("minilmv2-l6-mnli")
    mdeb = load_nli("mdeberta-mnli")

    suite = read_jsonl(ROOT / "data" / "eval" / "v9" / "v9_4_score_suite.jsonl")
    train_items = []
    cal_items = []
    for r in suite:
        item = {
            "id": r["id"],
            "source": "v94_score_suite",
            "language": r["language"],
            "query": r["text"],
            "rubric": r["rubric"],
            "levels": level_strings(r["rubric"]["levels"]),
            "gold_level": r["gold_level"],
            "gold_score": r["gold_score"],
        }
        if r["split"] == "train":
            train_items.append(item)
        elif r["split"] == "cal":
            cal_items.append(item)

    # Non-sealed Kit-JEV calibration Score questions (NEVER reading validation or sealed_final!)
    kit = read_json(ROOT / "data" / "kit_jev_100.json")
    kit_cal_items = []
    for app in kit["apps"]:
        p = kit_partition(app["id"])
        if p != "calibration":
            continue
        for c_idx, c in enumerate(app.get("casos", [])):
            st_msg = extract_msg_from_state(c["request"]["state"])
            for qid, q in c["request"]["questions"].items():
                if q["type"] != "score" or not q.get("criteria"):
                    continue
                crit = q["criteria"]
                lvls = level_strings(crit if isinstance(crit, list) else crit.get("levels", []))
                if len(lvls) < 2:
                    continue
                inst = (q.get("instructions") or "").strip()
                query = f"{st_msg} | {inst}" if inst else st_msg
                exp_raw = c.get("esperado", {}).get(qid)
                gold_lvl = None
                if isinstance(exp_raw, (int, float)):
                    gold_lvl = int(round(exp_raw))
                elif isinstance(exp_raw, list) and exp_raw:
                    gold_lvl = int(round(sum(exp_raw) / len(exp_raw)))
                rubric_obj = crit if isinstance(crit, dict) else {"direction": "ascending", "min": 0.0, "max": float(len(lvls) - 1), "levels": crit}
                kit_cal_items.append(
                    {
                        "id": f"kit-cal-{app['id']}-{c_idx}-{qid}",
                        "source": "kit_jev_calibration",
                        "language": "pt-BR",
                        "query": query,
                        "rubric": rubric_obj,
                        "levels": lvls,
                        "gold_level": gold_lvl,
                        "gold_score": float(gold_lvl) if gold_lvl is not None else None,
                    }
                )

    cal_metrics, _ = score_dataset_with_teachers(cal_items, e5, minilm, mdeb)
    kit_cal_metrics, kit_cal_recs = score_dataset_with_teachers(kit_cal_items, e5, minilm, mdeb)
    train_metrics, train_recs = score_dataset_with_teachers(train_items, e5, minilm, mdeb)

    external_llm_status = {
        "status": "blocked",
        "configured_api_key": bool(os.environ.get("OPENAI_API_KEY") or os.environ.get("ALR_TEACHER_API_KEY")),
        "reason": "Offline environment with no external OpenAI-compatible credentials or live teacher endpoint.",
    }

    quality_doc = {
        "schema": 1,
        "local_onnx_models": ["e5-small", "minilmv2-l6-mnli", "mdeberta-mnli"],
        "external_llm_teacher": external_llm_status,
        "v94_score_cal_36": cal_metrics,
        "kit_jev_calibration_68_labeled": kit_cal_metrics,
        "v94_score_train_92_sanity": train_metrics,
        "leakage_guarantee": "Eval split and sealed_final never touched for teacher calibration or target caching.",
    }
    OUT_QUALITY.write_text(json.dumps(quality_doc, indent=2) + "\n", encoding="utf-8")

    cache_doc = {
        "schema": 1,
        "train_records": train_recs,
        "kit_calibration_records": kit_cal_recs,
    }
    OUT_CACHE.write_text(json.dumps(cache_doc, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    print(
        f"Score teachers cal_36: e5={cal_metrics['e5_small']['exact']:.3f} "
        f"minilm={cal_metrics['minilmv2_l6_mnli']['exact']:.3f} "
        f"mdeb={cal_metrics['mdeberta_mnli']['exact']:.3f} "
        f"d4={cal_metrics['d4_multi_teacher']['exact']:.3f} (within1={cal_metrics['d4_multi_teacher']['within_one']:.3f}) | "
        f"kit_cal_68 d4_within1={kit_cal_metrics['d4_multi_teacher']['within_one']:.3f}"
    )


if __name__ == "__main__":
    main()
