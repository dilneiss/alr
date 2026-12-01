"""ALR V9.3 Step 3 (Tracks D & E) — NLI Teacher & ASSIN2 Hygiene Audit.

Audits every locally available ONNX NLI model (`minilmv2-l6-mnli`, `mdeberta-mnli`),
verifies config.json label ordering explicitly before mapping logits, measures
3-way EN/PT-BR diagnostic accuracy, agreement, speed, ASSIN2 validation (490 clean
pairs), and ASSIN2 120 missing-candidate distractors / similarity buckets.

Strictly read-only on `data/datasets/dev_export/` and `data/eval/`. Never accesses
`final_test`, `sealed_final`, or `data/datasets/raw/`.
"""

from __future__ import annotations

import json
import time
import unicodedata
from collections import Counter
from pathlib import Path

import numpy as np
import onnxruntime as ort
from scipy.special import softmax
from tokenizers import Tokenizer

ROOT = Path(__file__).resolve().parents[1]
DEV = ROOT / "data" / "datasets" / "dev_export"
EVAL = ROOT / "data" / "eval" / "v9"
OUT_NLI = ROOT / "data" / "audit" / "v9" / "v9.3-nli-teacher-audit.json"
OUT_ASSIN = ROOT / "data" / "audit" / "v9" / "v9.3-assin2-audit.json"


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower().strip()) if not unicodedata.combining(c)
    )


def read_jsonl(p: Path) -> list[dict]:
    return [json.loads(l) for l in p.read_text(encoding="utf-8").splitlines() if l.strip()]


DIAGNOSTIC_CASES = [
    # English Entailment / Contradiction / Neutral (15)
    ("en", "entailment", "entailment", "The refund was issued yesterday by billing.", "A refund was issued."),
    ("en", "contradiction", "negation", "The customer explicitly said they do not want a refund.", "The customer wants a refund."),
    ("en", "contradiction", "negative_concord_en", "Nothing was refunded and the charge was not reversed either.", "The charge was reversed."),
    ("en", "neutral", "missing_context", "The parcel arrived damaged at the warehouse.", "The customer paid for express shipping."),
    ("en", "neutral", "hypothetical", "If the parcel does not arrive by Friday the customer will ask for a refund.", "The parcel did not arrive."),
    ("en", "entailment", "temporal_latest", "The parcel was not delivered yesterday. It was delivered today.", "The parcel was delivered."),
    ("en", "contradiction", "correction", "The address was wrong. Actually, the address is correct.", "The address is currently wrong."),
    ("en", "entailment", "entity_scope", "The card was blocked. The account was not blocked.", "The card was blocked."),
    ("en", "neutral", "entity_isolation", "The primary card is active. The spare card was stolen.", "The primary card was stolen."),
    ("en", "contradiction", "antonym", "The connection is broken on both primary links.", "The connection is working."),
    ("en", "contradiction", "quantity_mismatch", "The limit is at most 50 dollars per transaction.", "Transactions over 200 dollars are within the limit."),
    ("en", "entailment", "quantity_sat", "The user submitted 3 receipts totaling 180 dollars.", "More than 2 receipts were submitted."),
    ("en", "contradiction", "role_swap", "Alice transferred 500 dollars to Bob.", "Bob transferred 500 dollars to Alice."),
    ("en", "entailment", "compatible_but", "The refund was issued but the customer has not received it.", "The refund was issued."),
    ("en", "neutral", "quoted_condition", "The agent suggested waiting until Tuesday for settlement.", "Settlement has failed."),
    # Portuguese (PT-BR) Entailment / Contradiction / Neutral (15)
    ("pt-BR", "entailment", "entailment", "O reembolso foi estornado ontem pelo financeiro.", "O reembolso foi feito."),
    ("pt-BR", "contradiction", "negative_concord_pt", "Nao recebi nenhum estorno nem devolucao do pagamento.", "O pagamento foi devolvido."),
    ("pt-BR", "neutral", "missing_context", "O pedido foi enviado para o endereco cadastrado.", "O cliente escolheu entrega expressa."),
    ("pt-BR", "contradiction", "source_claim_opposite", "A transportadora disse que o endereco estava errado.", "O endereco estava correto."),
    ("pt-BR", "neutral", "hypothetical", "Se o pacote nao chegar ate sexta, pedirei cancelamento.", "O pacote nao chegou."),
    ("pt-BR", "entailment", "temporal_latest", "O pagamento falhou ontem, mas foi aprovado hoje.", "O pagamento foi aprovado."),
    ("pt-BR", "contradiction", "correction", "O cartao estava bloqueado. Na verdade, o cartao foi desbloqueado agora.", "O cartao continua bloqueado."),
    ("pt-BR", "entailment", "entity_scope", "O cartao principal esta ativo; o cartao adicional foi bloqueado.", "O cartao adicional foi bloqueado."),
    ("pt-BR", "neutral", "entity_isolation", "O cartao principal esta ativo; o cartao adicional foi roubado.", "O cartao principal foi roubado."),
    ("pt-BR", "contradiction", "antonym", "O servico esta indisponivel e fechado para manutencao.", "O servico esta disponivel."),
    ("pt-BR", "contradiction", "quantity_mismatch", "O limite diario maximo e de cem reais.", "O usuario pode sacar quinhentos reais por dia dentro do limite."),
    ("pt-BR", "entailment", "quantity_sat", "O cliente enviou quatro comprovantes validos hoje.", "Pelo menos tres comprovantes foram enviados."),
    ("pt-BR", "contradiction", "role_swap", "A loja cancelou o pedido do comprador antes do envio.", "O comprador cancelou o pedido da loja."),
    ("pt-BR", "entailment", "compatible_but", "O estorno ja foi processado, porem ainda nao aparece na fatura.", "O estorno ja foi processado."),
    ("pt-BR", "neutral", "quoted_hedged", "A equipe prometeu analisar o chamado ate amanha.", "O chamado ja foi aprovado."),
]


def load_nli_model(slug: str):
    d = ROOT / "models" / "semantic" / slug
    cfg = json.loads((d / "config.json").read_text(encoding="utf-8"))
    id2label = {int(k): v.lower() for k, v in cfg["id2label"].items()}
    label_order = [id2label[i] for i in range(len(id2label))]
    tok = Tokenizer.from_file(str(d / "tokenizer.json"))
    tok.enable_truncation(max_length=256)
    tok.enable_padding(pad_id=int(cfg.get("pad_token_id", 0)))
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 6
    opts.inter_op_num_threads = 1
    sess = ort.InferenceSession(str(d / "model.onnx"), sess_options=opts, providers=["CPUExecutionProvider"])
    in_names = [i.name for i in sess.get_inputs()]
    return sess, tok, in_names, label_order, cfg


def run_nli(sess, tok, in_names, label_order, pairs: list[tuple[str, str]], batch_size: int = 16):
    ie = label_order.index("entailment")
    ineu = label_order.index("neutral")
    ic = label_order.index("contradiction")
    out = []
    t0 = time.perf_counter()
    for i in range(0, len(pairs), batch_size):
        encs = tok.encode_batch(pairs[i : i + batch_size])
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in in_names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        logits = sess.run(None, ins)[0]
        probs = softmax(logits, axis=1)
        for p in probs:
            pe, pn, pc = float(p[ie]), float(p[ineu]), float(p[ic])
            pred = (
                "entailment"
                if pe >= max(pn, pc)
                else ("contradiction" if pc >= max(pe, pn) else "neutral")
            )
            out.append({"pred": pred, "p_e": pe, "p_n": pn, "p_c": pc})
    dt = time.perf_counter() - t0
    return out, dt


def roc_auc_list(scores: list[tuple[float, bool]]) -> float:
    n_pos = sum(1 for _, y in scores if y)
    n_neg = len(scores) - n_pos
    if n_pos == 0 or n_neg == 0:
        return 0.5
    s = sorted(scores, key=lambda x: x[0])
    rsum = 0.0
    i = 0
    while i < len(s):
        j = i + 1
        while j < len(s) and abs(s[j][0] - s[i][0]) <= 1e-12:
            j += 1
        avg_r = 0.5 * (i + 1 + j)
        rsum += avg_r * sum(1 for _, y in s[i:j] if y)
        i = j
    return (rsum - n_pos * (n_pos + 1) / 2.0) / (n_pos * n_neg)


def main() -> None:
    splits = json.loads((EVAL / "natural_splits.json").read_text(encoding="utf-8"))
    a_ex = set(splits["assin2"]["excluded_val_ids"])
    a_val_all = read_jsonl(DEV / "assin2" / "validation.jsonl")
    a_val = [r for r in a_val_all if r["id"] not in a_ex]
    a_cal = read_jsonl(DEV / "assin2" / "calibration.jsonl")
    a_tr = read_jsonl(DEV / "assin2" / "train.jsonl")

    # 1. NLI Teacher Audit
    diag_pairs = [(p, h) for _, _, _, p, h in DIAGNOSTIC_CASES]
    assin_pairs = [(r["premise"], r["hypothesis"]) for r in a_val]

    models_out = {}
    per_model_assin_preds = {}
    for slug in ("minilmv2-l6-mnli", "mdeberta-mnli"):
        d = ROOT / "models" / "semantic" / slug
        if not (d / "model.onnx").is_file():
            continue
        sess, tok, in_names, label_order, cfg = load_nli_model(slug)
        dpreds, dtime = run_nli(sess, tok, in_names, label_order, diag_pairs, batch_size=16)
        apreds, atime = run_nli(sess, tok, in_names, label_order, assin_pairs, batch_size=32)
        per_model_assin_preds[slug] = apreds

        by_lang = Counter()
        by_lang_tot = Counter()
        by_class = Counter()
        by_class_tot = Counter()
        misses = []
        for (lang, exp, phen, p, h), r in zip(DIAGNOSTIC_CASES, dpreds):
            by_lang_tot[lang] += 1
            by_class_tot[exp] += 1
            if r["pred"] == exp:
                by_lang[lang] += 1
                by_class[exp] += 1
            else:
                misses.append({"lang": lang, "phenomenon": phen, "expected": exp, "got": r, "premise": p, "hypothesis": h})

        # ASSIN2 validation metrics
        tp = fp = fn = tn = 0
        auc_pts = []
        pred_contra_on_none = 0
        pred_neut_on_none = 0
        for row, r in zip(a_val, apreds):
            gold = row["entailment"] == "entailment"
            auc_pts.append((r["p_e"], gold))
            pe_wins = r["pred"] == "entailment"
            if gold and pe_wins:
                tp += 1
            elif (not gold) and pe_wins:
                fp += 1
            elif gold and (not pe_wins):
                fn += 1
            else:
                tn += 1
            if not gold:
                if r["pred"] == "contradiction":
                    pred_contra_on_none += 1
                elif r["pred"] == "neutral":
                    pred_neut_on_none += 1

        models_out[slug] = {
            "upstream": cfg.get("_name_or_path"),
            "architecture": (cfg.get("architectures") or ["unknown"])[0],
            "model_onnx_bytes": (d / "model.onnx").stat().st_size,
            "manifest_present": (d / "manifest.json").is_file(),
            "config_id2label_verified": cfg.get("id2label"),
            "label_order": label_order,
            "input_names": in_names,
            "diagnostic_30": {
                "total": len(DIAGNOSTIC_CASES),
                "correct": sum(by_lang.values()),
                "accuracy": sum(by_lang.values()) / len(DIAGNOSTIC_CASES),
                "by_language": {k: {"correct": by_lang[k], "total": by_lang_tot[k], "rate": by_lang[k] / by_lang_tot[k]} for k in by_lang_tot},
                "by_expected_class": {k: {"correct": by_class[k], "total": by_class_tot[k], "rate": by_class[k] / by_class_tot[k]} for k in by_class_tot},
                "elapsed_seconds": dtime,
                "misses": misses,
            },
            "assin2_validation_490": {
                "total": len(a_val),
                "binary_acc": (tp + tn) / len(a_val),
                "entailment_precision": tp / max(1, tp + fp),
                "entailment_recall": tp / max(1, tp + fn),
                "none_precision": tn / max(1, tn + fn),
                "none_recall": tn / max(1, tn + fp),
                "auroc": roc_auc_list(auc_pts),
                "tp": tp,
                "fp": fp,
                "fn": fn,
                "tn": tn,
                "none_predicted_contradiction": pred_contra_on_none,
                "none_predicted_neutral": pred_neut_on_none,
                "elapsed_seconds": atime,
                "ms_per_pair": (atime * 1000.0) / len(a_val),
            },
        }

    # Compare teacher agreement on ASSIN2 val (490)
    agreement = {}
    if "minilmv2-l6-mnli" in per_model_assin_preds and "mdeberta-mnli" in per_model_assin_preds:
        p1 = per_model_assin_preds["minilmv2-l6-mnli"]
        p2 = per_model_assin_preds["mdeberta-mnli"]
        same_3 = sum(1 for a, b in zip(p1, p2) if a["pred"] == b["pred"])
        same_bin = sum(1 for a, b in zip(p1, p2) if (a["pred"] == "entailment") == (b["pred"] == "entailment"))
        mdeb_right_mini_wrong = 0
        mini_right_mdeb_wrong = 0
        for r, a, b in zip(a_val, p1, p2):
            g = r["entailment"] == "entailment"
            ok1 = (a["pred"] == "entailment") == g
            ok2 = (b["pred"] == "entailment") == g
            if ok2 and not ok1:
                mdeb_right_mini_wrong += 1
            elif ok1 and not ok2:
                mini_right_mdeb_wrong += 1
        agreement = {
            "assin2_3way_agreement": same_3 / len(a_val),
            "assin2_binary_agreement": same_bin / len(a_val),
            "mdeberta_right_minilm_wrong": mdeb_right_mini_wrong,
            "minilm_right_mdeberta_wrong": mini_right_mdeb_wrong,
        }

    OUT_NLI.write_text(
        json.dumps({"schema_version": 1, "models": models_out, "teacher_agreement": agreement}, indent=2),
        encoding="utf-8",
    )

    # 2. ASSIN2 Split & 120 Missing-Candidate Hygiene Audit (§20, §23)
    val_texts = {fold_text(r["premise"]) for r in a_val_all} | {fold_text(r["hypothesis"]) for r in a_val_all}
    val_pairs = {(fold_text(r["premise"]), fold_text(r["hypothesis"])) for r in a_val_all}
    cal_texts = {fold_text(r["premise"]) for r in a_cal} | {fold_text(r["hypothesis"]) for r in a_cal}

    def overlap_breakdown(rows):
        ex_p = sum((fold_text(r["premise"]), fold_text(r["hypothesis"])) in val_pairs for r in rows)
        rev_p = sum((fold_text(r["hypothesis"]), fold_text(r["premise"])) in val_pairs for r in rows)
        text_in_val = sum((fold_text(r["premise"]) in val_texts or fold_text(r["hypothesis"]) in val_texts) for r in rows)
        text_in_val_cal = sum(
            (
                fold_text(r["premise"]) in val_texts
                or fold_text(r["hypothesis"]) in val_texts
                or fold_text(r["premise"]) in cal_texts
                or fold_text(r["hypothesis"]) in cal_texts
            )
            for r in rows
        )
        return {
            "total": len(rows),
            "exact_pair_in_val": ex_p,
            "reversed_pair_in_val": rev_p,
            "either_sentence_in_val": text_in_val,
            "strict_retained_vs_val": len(rows) - text_in_val,
            "either_sentence_in_val_or_cal": text_in_val_cal,
            "strict_retained_vs_val_and_cal": len(rows) - text_in_val_cal,
        }

    a_neg = [r for r in a_val if r["entailment"] != "entailment"]
    mdeb_by_id = {r["id"]: pred for r, pred in zip(a_val, per_model_assin_preds.get("mdeberta-mnli", []))}
    ent_pairs = {(fold_text(r["premise"]), fold_text(r["hypothesis"])) for r in a_val_all if r["entailment"] == "entailment"}

    miss_audit_rows = []
    diff_idx = 0
    dup_cnt = 0
    ent_leak = 0
    mdeb_ent_cnt = 0
    high_sim_cnt = 0
    for i, r in enumerate(a_neg[:120]):
        h2_full = a_neg[(i * 5 + 3) % len(a_neg)]["hypothesis"]
        h3_full = a_neg[(i * 9 + 11) % len(a_neg)]["hypothesis"]
        h2_120 = a_neg[:120][(i * 5 + 3) % 120]["hypothesis"]
        h3_120 = a_neg[:120][(i * 9 + 11) % 120]["hypothesis"]
        if (h2_full != h2_120) or (h3_full != h3_120):
            diff_idx += 1
        cands = [r["hypothesis"], h2_full, h3_full]
        if len({fold_text(c) for c in cands}) < 3:
            dup_cnt += 1
        if any((fold_text(r["premise"]), fold_text(c)) in ent_pairs for c in cands):
            ent_leak += 1
        mp = mdeb_by_id.get(r["id"], {})
        if mp.get("pred") == "entailment":
            mdeb_ent_cnt += 1
        if r.get("similarity", 0.0) >= 4.0:
            high_sim_cnt += 1
        if r.get("similarity", 0.0) >= 4.5 or mp.get("p_e", 0.0) >= 0.85:
            miss_audit_rows.append(
                {
                    "id": r["id"],
                    "similarity": r.get("similarity"),
                    "premise": r["premise"],
                    "hypothesis": r["hypothesis"],
                    "mdeberta": mp,
                }
            )

    assin_out = {
        "schema_version": 1,
        "split_overlap_breakdown": {
            "train": overlap_breakdown(a_tr),
            "calibration": overlap_breakdown(a_cal),
            "validation_total": len(a_val_all),
            "validation_clean": len(a_val),
            "validation_entailment": sum(r["entailment"] == "entailment" for r in a_val),
            "validation_none": len(a_neg),
        },
        "assin2_missing_120_audit": {
            "total": 120,
            "items_differing_between_mod_len_and_mod_120": diff_idx,
            "duplicate_candidate_texts": dup_cnt,
            "gold_entailment_leak_in_distractors": ent_leak,
            "h1_similarity_ge_4_0": high_sim_cnt,
            "h1_predicted_entailment_by_mdeberta": mdeb_ent_cnt,
            "mdeberta_high_confidence_or_high_sim_cases_sample": miss_audit_rows[:25],
        },
    }
    OUT_ASSIN.write_text(json.dumps(assin_out, indent=2), encoding="utf-8")
    print(f"Wrote {OUT_NLI} and {OUT_ASSIN}")


if __name__ == "__main__":
    main()
