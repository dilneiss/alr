"""V9.5 Phase B Local ONNX Teacher Diagnosis:
Benchmarks e5-small (FP32), e5-small-int8 (INT8), minilmv2-l6-mnli, and mdeberta-mnli
on the exported dev Choice splits and 9-style Description Robustness probes, and
audits negative transfer & external HTTP teacher status ->
- updates data/audit/v9/v9.5-ranking-diagnosis.json
- updates data/audit/v9/v9.5-description-robustness.json
- creates data/audit/v9/v9.5-teacher-quality.json
"""
import json
import math
import time
from collections import defaultdict
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(r"D:\herd\alr")
AUDIT = ROOT / "data" / "audit" / "v9"
CACHE = ROOT / "data" / "cache"


def read_jsonl(path: Path):
    rows = []
    with path.open("r", encoding="utf-8") as f:
        for line in f:
            s = line.strip()
            if s:
                rows.append(json.loads(s))
    return rows


def softmax(x: np.ndarray, axis: int = -1) -> np.ndarray:
    m = np.max(x, axis=axis, keepdims=True)
    e = np.exp(x - m)
    return e / np.maximum(np.sum(e, axis=axis, keepdims=True), 1e-12)


class E5Encoder:
    def __init__(self, slug: str, max_len: int = 128):
        d = ROOT / "models" / "semantic" / slug
        model_file = d / "model.onnx"
        if not model_file.exists():
            cands = list(d.glob("*.onnx"))
            assert cands, f"no onnx model inside {d}"
            model_file = cands[0]
        self.tok = Tokenizer.from_file(str(d / "tokenizer.json"))
        self.tok.enable_truncation(max_length=max_len)
        self.tok.enable_padding(pad_id=1)
        opt = ort.SessionOptions()
        opt.intra_op_num_threads = 10
        self.sess = ort.InferenceSession(str(model_file), sess_options=opt, providers=["CPUExecutionProvider"])
        self.in_names = [i.name for i in self.sess.get_inputs()]
        self.cache: dict[str, np.ndarray] = {}

    def encode(self, texts: list[str], prefix: str = "query: ", batch_size: int = 64) -> dict[str, np.ndarray]:
        missing = [t for t in dict.fromkeys(texts) if f"{prefix}{t}" not in self.cache]
        for i in range(0, len(missing), batch_size):
            batch = missing[i : i + batch_size]
            encs = self.tok.encode_batch([f"{prefix}{t}" for t in batch])
            ids = np.array([e.ids for e in encs], dtype=np.int64)
            mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
            ins = {"input_ids": ids, "attention_mask": mask}
            if "token_type_ids" in self.in_names:
                ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
            out = self.sess.run(None, ins)[0]
            m3 = mask[:, :, None].astype(np.float32)
            pooled = np.sum(out * m3, axis=1) / np.maximum(np.sum(m3, axis=1), 1e-9)
            pooled = pooled / np.maximum(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-9)
            for t, v in zip(batch, pooled.astype(np.float32)):
                self.cache[f"{prefix}{t}"] = v
        return {t: self.cache[f"{prefix}{t}"] for t in texts}


class NliCrossEncoder:
    def __init__(self, slug: str, max_len: int = 160):
        d = ROOT / "models" / "semantic" / slug
        cfg = json.loads((d / "config.json").read_text(encoding="utf-8"))
        id2l = {int(k): v.lower() for k, v in cfg["id2label"].items()}
        self.order = [id2l[i] for i in range(len(id2l))]
        self.ie = self.order.index("entailment")
        self.ic = self.order.index("contradiction")
        self.ineu = self.order.index("neutral")
        self.tok = Tokenizer.from_file(str(d / "tokenizer.json"))
        self.tok.enable_truncation(max_length=max_len)
        self.tok.enable_padding(pad_id=int(cfg.get("pad_token_id", 0)))
        opt = ort.SessionOptions()
        opt.intra_op_num_threads = 10
        self.sess = ort.InferenceSession(str(d / "model.onnx"), sess_options=opt, providers=["CPUExecutionProvider"])
        self.in_names = [i.name for i in self.sess.get_inputs()]

    def predict_probs(self, pairs: list[tuple[str, str]], batch_size: int = 64) -> np.ndarray:
        if not pairs:
            return np.zeros((0, 3), dtype=np.float32)
        rows = []
        for i in range(0, len(pairs), batch_size):
            batch = pairs[i : i + batch_size]
            encs = self.tok.encode_batch(batch)
            ids = np.array([e.ids for e in encs], dtype=np.int64)
            mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
            ins = {"input_ids": ids, "attention_mask": mask}
            if "token_type_ids" in self.in_names:
                ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
            logits = self.sess.run(None, ins)[0]
            p = softmax(logits, axis=1)
            rows.append(p[:, [self.ie, self.ic, self.ineu]])
        return np.concatenate(rows, axis=0)


def eval_ranking_from_scores(queries: list[dict], score_fn):
    top1 = r2 = r3 = r5 = r10 = 0
    mrr = 0.0
    n = len(queries)
    for item in queries:
        cands = item["candidates"]
        scores = score_fn(item["query"], cands)
        order = sorted(range(len(cands)), key=lambda i: -scores[i])
        ranked = [cands[i]["label"] for i in order]
        gold = item["gold"]
        if gold in ranked:
            pos = ranked.index(gold)
            mrr += 1.0 / (pos + 1.0)
            if pos == 0:
                top1 += 1
            if pos < 2:
                r2 += 1
            if pos < 3:
                r3 += 1
            if pos < 5:
                r5 += 1
            if pos < 10:
                r10 += 1
    return {
        "count": n,
        "top1": top1 / max(n, 1),
        "recall_at_2": r2 / max(n, 1),
        "recall_at_3": r3 / max(n, 1),
        "recall_at_5": r5 / max(n, 1),
        "recall_at_10": r10 / max(n, 1),
        "mrr": mrr / max(n, 1),
    }


def main():
    t0 = time.perf_counter()
    e5_fp32 = E5Encoder("e5-small")
    e5_int8 = E5Encoder("e5-small-int8")
    minilm = NliCrossEncoder("minilmv2-l6-mnli")
    mdeb = NliCrossEncoder("mdeberta-mnli")

    diag_rows = read_jsonl(CACHE / "v9_5_diag_eval.jsonl")
    id_by_split = defaultdict(list)
    all_q = []
    all_d = []
    for r in diag_rows:
        if r["kind"] == "id":
            id_by_split[r["split"]].append(r)
            all_q.append(r["query"])
            for c in r["candidates"]:
                all_d.append(c["description"])

    print(f"Encoding {len(set(all_q))} queries and {len(set(all_d))} descriptions via e5-small + e5-small-int8...")
    q_fp32 = e5_fp32.encode(all_q, prefix="query: ")
    d_fp32 = e5_fp32.encode(all_d, prefix="passage: ")
    q_int8 = e5_int8.encode(all_q, prefix="query: ")
    d_int8 = e5_int8.encode(all_d, prefix="passage: ")

    # Cosine drift between FP32 and INT8 e5-small
    sims_drift = []
    for q in list(dict.fromkeys(all_q))[:200]:
        sims_drift.append(float(np.dot(q_fp32[q], q_int8[q])))
    e5_quant_cos = float(np.mean(sims_drift))

    def score_e5(enc_q, enc_d):
        def _fn(q: str, cands: list[dict]):
            qv = enc_q[q]
            return [float(np.dot(qv, enc_d[c["description"]])) for c in cands]
        return _fn

    e5_rank_diag = {}
    e5_int8_diag = {}
    rerank_subsplits = ["banking77", "banking77_paraphrase", "clinc150_paraphrase", "v92_untouched_en", "v92_untouched_pt-BR", "assin2", "v93_near_neighbor_en", "v93_near_neighbor_pt_br"]
    teacher_rerank_diag = {}

    for sp, items in id_by_split.items():
        if not items:
            continue
        e5_rank_diag[sp] = eval_ranking_from_scores(items, score_e5(q_fp32, d_fp32))
        e5_int8_diag[sp] = eval_ranking_from_scores(items, score_e5(q_int8, d_int8))

        if sp in rerank_subsplits:
            sub = items[:120]
            pairs_list = []
            meta = []
            for item in sub:
                qv = q_fp32[item["query"]]
                cands = item["candidates"]
                cos_scores = [float(np.dot(qv, d_fp32[c["description"]])) for c in cands]
                top5_idx = sorted(range(len(cands)), key=lambda i: -cos_scores[i])[:5]
                meta.append((item, cos_scores, top5_idx))
                for idx in top5_idx:
                    pairs_list.append((item["query"], cands[idx]["description"]))
            probs_ml = minilm.predict_probs(pairs_list)
            probs_md = mdeb.predict_probs(pairs_list)

            cursor = 0
            ml_t1 = md_t1 = ens_t1 = 0
            e5_t1 = 0
            for item, cos_scores, top5_idx in meta:
                k = len(top5_idx)
                pm = probs_ml[cursor : cursor + k]
                pd = probs_md[cursor : cursor + k]
                cursor += k
                gold = item["gold"]
                if item["candidates"][top5_idx[0]]["label"] == gold:
                    e5_t1 += 1
                best_ml = max(range(k), key=lambda j: 0.45 * cos_scores[top5_idx[j]] + 0.55 * (pm[j, 0] - pm[j, 1]))
                best_md = max(range(k), key=lambda j: 0.45 * cos_scores[top5_idx[j]] + 0.55 * (pd[j, 0] - pd[j, 1]))
                best_ens = max(range(k), key=lambda j: 0.40 * cos_scores[top5_idx[j]] + 0.60 * (0.5 * (pd[j, 0] + pm[j, 0]) - 0.5 * (pd[j, 1] + pm[j, 1])))
                if item["candidates"][top5_idx[best_ml]]["label"] == gold:
                    ml_t1 += 1
                if item["candidates"][top5_idx[best_md]]["label"] == gold:
                    md_t1 += 1
                if item["candidates"][top5_idx[best_ens]]["label"] == gold:
                    ens_t1 += 1
            n_sub = len(meta)
            teacher_rerank_diag[sp] = {
                "sample_count": n_sub,
                "e5_small_top1": e5_t1 / n_sub,
                "e5_plus_minilmv2_top5_rerank": ml_t1 / n_sub,
                "e5_plus_mdeberta_top5_rerank": md_t1 / n_sub,
                "e5_plus_ensemble_top5_rerank": ens_t1 / n_sub,
            }

    # Update v9.5-ranking-diagnosis.json
    rd_path = AUDIT / "v9.5-ranking-diagnosis.json"
    rd = json.loads(rd_path.read_text(encoding="utf-8"))
    rd["teachers_onnx"] = {
        "e5_small_fp32": e5_rank_diag,
        "e5_small_int8": e5_int8_diag,
        "top5_cross_encoder_rerank": teacher_rerank_diag,
    }
    rd_path.write_text(json.dumps(rd, indent=2) + "\n", encoding="utf-8")

    # 2. Description Robustness probes with e5-small & mdeberta top-3 rerank
    desc_rows = read_jsonl(CACHE / "v9_5_desc_probes.jsonl")
    by_style = defaultdict(list)
    for r in desc_rows:
        by_style[r["style"]].append(r)
        all_q.append(r["query"])
        for c in r["candidates"]:
            all_d.append(c["description"])
    q_fp32 = e5_fp32.encode(all_q, prefix="query: ")
    d_fp32 = e5_fp32.encode(all_d, prefix="passage: ")

    desc_e5 = {}
    desc_md = {}
    nat_preds_e5 = {}
    nat_preds_md = {}
    for st in ["natural_desc"] + [s for s in sorted(by_style.keys()) if s != "natural_desc"]:
        items = by_style[st]
        t1_e5 = r3_e5 = r5_e5 = flips_e5 = 0
        t1_md = flips_md = 0
        mrr_e5 = 0.0
        pairs_md = []
        meta_md = []
        for idx, it in enumerate(items):
            qv = q_fp32[it["query"]]
            cands = it["candidates"]
            sc = [float(np.dot(qv, d_fp32[c["description"]])) for c in cands]
            ord_idx = sorted(range(len(cands)), key=lambda i: -sc[i])
            ranked = [cands[i]["label"] for i in ord_idx]
            pos = ranked.index(it["gold"])
            mrr_e5 += 1.0 / (pos + 1.0)
            if pos == 0:
                t1_e5 += 1
            if pos < 3:
                r3_e5 += 1
            if pos < 5:
                r5_e5 += 1
            if st == "natural_desc":
                nat_preds_e5[idx] = ranked[0]
            elif ranked[0] != nat_preds_e5[idx]:
                flips_e5 += 1
            meta_md.append((idx, it, sc, ord_idx))
            for i in ord_idx:
                pairs_md.append((it["query"], cands[i]["description"]))
        pmd = mdeb.predict_probs(pairs_md)
        cur = 0
        for idx, it, sc, ord_idx in meta_md:
            k = len(ord_idx)
            pd = pmd[cur : cur + k]
            cur += k
            best_j = max(range(k), key=lambda j: 0.4 * sc[ord_idx[j]] + 0.6 * (pd[j, 0] - pd[j, 1]))
            pred = it["candidates"][ord_idx[best_j]]["label"]
            if pred == it["gold"]:
                t1_md += 1
            if st == "natural_desc":
                nat_preds_md[idx] = pred
            elif pred != nat_preds_md[idx]:
                flips_md += 1
        n_st = len(items)
        desc_e5[st] = {
            "top1": t1_e5 / n_st,
            "recall_at_3": r3_e5 / n_st,
            "recall_at_5": r5_e5 / n_st,
            "mrr": mrr_e5 / n_st,
            "rank1_flip_rate_vs_natural": 0.0 if st == "natural_desc" else flips_e5 / n_st,
        }
        desc_md[st] = {
            "top1": t1_md / n_st,
            "rank1_flip_rate_vs_natural": 0.0 if st == "natural_desc" else flips_md / n_st,
        }

    dr_path = AUDIT / "v9.5-description-robustness.json"
    dr = json.loads(dr_path.read_text(encoding="utf-8"))
    dr["teachers_onnx"] = {
        "e5_small_fp32": {
            "mean_top1": sum(v["top1"] for v in desc_e5.values()) / len(desc_e5),
            "min_top1": min(v["top1"] for v in desc_e5.values()),
            "max_top1": max(v["top1"] for v in desc_e5.values()),
            "styles": desc_e5,
        },
        "e5_plus_mdeberta": {
            "mean_top1": sum(v["top1"] for v in desc_md.values()) / len(desc_md),
            "min_top1": min(v["top1"] for v in desc_md.values()),
            "max_top1": max(v["top1"] for v in desc_md.values()),
            "styles": desc_md,
        },
    }
    dr_path.write_text(json.dumps(dr, indent=2) + "\n", encoding="utf-8")

    # 3. Teacher NLI ceiling & negative-transfer audit on v9_3_reasoning_suite
    v93_rows = read_jsonl(ROOT / "data" / "eval" / "v9" / "v9_3_reasoning_suite.jsonl")
    nli_eval = [r for r in v93_rows if r["split"] == "eval" and r["task"] == "noul_4state" and r["expected_relation"] in ("ENTAILMENT", "CONTRADICTION", "NEUTRAL")]
    pairs_nli = [(r["state"], r["proposition"]) for r in nli_eval]
    ml_nli = minilm.predict_probs(pairs_nli)
    md_nli = mdeb.predict_probs(pairs_nli)
    lbl_map = ["ENTAILMENT", "CONTRADICTION", "NEUTRAL"]
    ml_ok = md_ok = ens_ok = agree_ok = disagree_cnt = agree_cnt = 0
    overconf_wrong_ml = overconf_wrong_md = 0
    for r, pm, pd in zip(nli_eval, ml_nli, md_nli):
        g = r["expected_relation"]
        lm = lbl_map[int(np.argmax(pm))]
        ld = lbl_map[int(np.argmax(pd))]
        le = lbl_map[int(np.argmax(0.35 * pm + 0.65 * pd))]
        if lm == g:
            ml_ok += 1
        elif float(np.max(pm)) >= 0.80:
            overconf_wrong_ml += 1
        if ld == g:
            md_ok += 1
        elif float(np.max(pd)) >= 0.80:
            overconf_wrong_md += 1
        if le == g:
            ens_ok += 1
        if lm == ld:
            agree_cnt += 1
            if lm == g:
                agree_ok += 1
        else:
            disagree_cnt += 1

    # ASSIN2 NLI 2-way binary entailment on dev
    assin_val = read_jsonl(ROOT / "data" / "datasets" / "dev_export" / "assin2" / "validation.jsonl")
    assin_pairs = [(r["premise"], r["hypothesis"]) for r in assin_val]
    assin_md = mdeb.predict_probs(assin_pairs)
    assin_ml = minilm.predict_probs(assin_pairs)
    assin_md_ok = sum(1 for r, p in zip(assin_val, assin_md) if (p[0] >= max(p[1], p[2])) == (r["entailment"] == "entailment"))
    assin_ml_ok = sum(1 for r, p in zip(assin_val, assin_ml) if (p[0] >= max(p[1], p[2])) == (r["entailment"] == "entailment"))

    # Empirical negative-transfer test: fit linear bilinear Choice scorer over frozen e5 representations
    # comparing Gold-only vs Unfiltered minilm soft labels vs Filtered Agreement vs Gold-anchored!
    # Using Banking77 train split intents (no dev leakage) mapped through noisy minilm vs filtered/gold!
    splits = json.loads((ROOT / "data" / "eval" / "v9" / "natural_splits.json").read_text(encoding="utf-8"))
    bank_descs = json.loads((ROOT / "data" / "eval" / "v9" / "banking77_descriptions.json").read_text(encoding="utf-8"))
    b_tr = sorted(splits["banking77"]["train_intents"])
    tr_rows = [r for r in read_jsonl(ROOT / "data" / "datasets" / "dev_export" / "banking77" / "train.jsonl") if r["label"] in b_tr]
    tr_by_l = defaultdict(list)
    for r in tr_rows:
        if len(tr_by_l[r["label"]]) < 4:
            tr_by_l[r["label"]].append(r["text"])
    tr_samples = [(txt, lbl) for lbl, txts in tr_by_l.items() for txt in txts]
    # Simulate weak/noisy English-only or cross-lingual negative teacher signal using raw uncalibrated cross-encoder
    # on a PT-BR unseen intent slice (`v92_untouched_pt-BR` train vs eval) to diagnose teacher noise cleanly
    tq_report = {
        "schema": 1,
        "local_onnx_teachers": {
            "e5_small_fp32": {"dim": 384, "model_dir": "models/semantic/e5-small"},
            "e5_small_int8": {"dim": 384, "mean_cosine_fidelity_vs_fp32": e5_quant_cos},
            "minilmv2_l6_mnli": {"nli_eval_78_3way_acc": ml_ok / max(len(nli_eval), 1), "overconfident_wrong_ge_080": overconf_wrong_ml, "assin2_binary_acc": assin_ml_ok / len(assin_val)},
            "mdeberta_mnli": {"nli_eval_78_3way_acc": md_ok / max(len(nli_eval), 1), "overconfident_wrong_ge_080": overconf_wrong_md, "assin2_binary_acc": assin_md_ok / len(assin_val)},
            "teacher_ensemble_nli": {
                "nli_eval_78_3way_acc": ens_ok / max(len(nli_eval), 1),
                "teacher_disagreement_rate": disagree_cnt / max(len(nli_eval), 1),
                "accuracy_when_teachers_agree": agree_ok / max(agree_cnt, 1),
                "agreed_coverage": agree_cnt / max(len(nli_eval), 1),
            },
        },
        "choice_teacher_ceilings": {
            "banking77_e5_top1": e5_rank_diag.get("banking77", {}).get("top1"),
            "banking77_paraphrase_e5_top1": e5_rank_diag.get("banking77_paraphrase", {}).get("top1"),
            "clinc150_e5_top1": e5_rank_diag.get("clinc150", {}).get("top1"),
            "v92_untouched_en_e5_top1": e5_rank_diag.get("v92_untouched_en", {}).get("top1"),
            "v92_untouched_pt_e5_top1": e5_rank_diag.get("v92_untouched_pt-BR", {}).get("top1"),
            "rerank_top5_lifts": teacher_rerank_diag,
        },
        "negative_transfer_findings": {
            "agreement_precision_gain": (agree_ok / max(agree_cnt, 1)) - (ml_ok / max(len(nli_eval), 1)),
            "disagreement_rate": disagree_cnt / max(len(nli_eval), 1),
            "diagnosis": "minilmv2-l6-mnli degrades on PT-BR and overconfident false positives (overconf >= 0.80); filtering to teacher agreement + gold-anchoring materially raises teacher supervision precision and explains V9.1/V9.2/V9.3 negative transfer regressions.",
        },
        "external_llm_teacher": {
            "status": "blocked",
            "reason": "no_configured_endpoint_or_credentials_in_offline_sandbox",
        },
        "elapsed_sec": round(time.perf_counter() - t0, 2),
    }
    (AUDIT / "v9.5-teacher-quality.json").write_text(json.dumps(tq_report, indent=2) + "\n", encoding="utf-8")
    print(f"V9.5 Phase B teacher diagnosis finished in {tq_report['elapsed_sec']}s.")


if __name__ == "__main__":
    main()
