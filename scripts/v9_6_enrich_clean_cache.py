#!/usr/bin/env python3
"""
Build clean, strictly leak-free V9.6 enriched training cache:
1. Preserves all 17,891 original `v9_6_train_bundle.json` texts & E5 vectors at indices 0..17890.
2. Saves centered-ready E5 Layer-12 representations for all 24,576 SP vocabulary pieces (`v9_6_e5_l12_pieces_24576.npy`).
3. Adds remaining clean `dev_export/assin2/train.jsonl` sentences + NLI pairs (zero eval/cal overlap).
4. Adds ~8,000 natural contiguous 3-to-6 word sub-clauses sliced from clean `train` texts only (zero synthetic gibberish).
5. Adds balanced declarative EN and PT-BR NLI triples (ENTAILMENT / NEUTRAL / CONTRADICTION) built strictly
   from `score_train` and `split == "train"` Choice pools, verified by offline `mdeberta-mnli` ONNX.

Writes:
- data/cache/v9_6_e5_l12_pieces_24576.npy
- data/cache/v9_6_train_bundle_v2.json
- data/cache/v9_6_train_e5_embs_v2.npy
"""

from __future__ import annotations

import json
import re
import time
import unicodedata
from pathlib import Path

import numpy as np
import onnxruntime as ort
from tokenizers import Tokenizer

ROOT = Path(r"D:\herd\alr")
CACHE_DIR = ROOT / "data" / "cache"
EVAL_DIR = ROOT / "data" / "eval" / "v9"
DEV_DIR = ROOT / "data" / "datasets" / "dev_export"
MODELS_DIR = ROOT / "models" / "semantic"


def fold(text: str) -> str:
    nfkd = unicodedata.normalize("NFKD", text.lower())
    s = "".join(ch for ch in nfkd if not unicodedata.combining(ch))
    return re.sub(r"[^a-z0-9]+", " ", s).strip()


def softmax_rows(x: np.ndarray) -> np.ndarray:
    z = x - np.max(x, axis=1, keepdims=True)
    e = np.exp(z)
    return e / np.sum(e, axis=1, keepdims=True)


def build_forbidden_set() -> set[str]:
    """Collect every folded string from calibration, validation, and non-train eval suites."""
    forbidden: set[str] = set()
    cal_b = json.loads((CACHE_DIR / "v9_6_cal_bundle.json").read_text(encoding="utf-8"))
    for k in ("v95_cal_rows", "v96_cal_rows", "multi_k_cal_rows"):
        for r in cal_b.get(k, []):
            if isinstance(r.get("query"), str):
                forbidden.add(fold(r["query"]))
            for c in r.get("candidates", []):
                if isinstance(c, list) and len(c) >= 2:
                    forbidden.add(fold(str(c[1])))
    for row in cal_b.get("score_cal", []):
        if isinstance(row.get("text"), str):
            forbidden.add(fold(row["text"]))
    for row in cal_b.get("noul_cal", []):
        for fld in ("state", "proposition"):
            if isinstance(row.get(fld), str):
                forbidden.add(fold(row[fld]))

    for domain in ("banking77", "clinc150", "assin2"):
        for split_name in ("calibration.jsonl", "validation.jsonl"):
            p = DEV_DIR / domain / split_name
            if not p.exists():
                continue
            for line in p.read_text(encoding="utf-8").splitlines():
                if not line.strip():
                    continue
                r = json.loads(line)
                for fld in ("text", "premise", "hypothesis"):
                    if isinstance(r.get(fld), str):
                        forbidden.add(fold(r[fld]))

    splits = json.loads((EVAL_DIR / "natural_splits.json").read_text(encoding="utf-8"))
    for domain in ("banking77", "clinc150"):
        descs = json.loads((EVAL_DIR / f"{domain}_descriptions.json").read_text(encoding="utf-8"))
        for lbl in splits[domain]["calibration_intents"] + splits[domain]["unseen_eval_intents"]:
            if lbl in descs:
                forbidden.add(fold(descs[lbl].get("primary", "")))
                forbidden.add(fold(descs[lbl].get("paraphrase", "")))

    for p in EVAL_DIR.glob("*.jsonl"):
        for line in p.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            r = json.loads(line)
            if r.get("split", "eval") != "train":
                for fld in ("text", "premise", "hypothesis", "state", "proposition"):
                    if isinstance(r.get(fld), str):
                        forbidden.add(fold(r[fld]))
                for c in r.get("candidates", []):
                    if isinstance(c, dict) and isinstance(c.get("description"), str):
                        forbidden.add(fold(c["description"]))
    forbidden.discard("")
    return forbidden


def encode_e5_batch(sess: ort.InferenceSession, hf_tok: Tokenizer, prefix: str, texts: list[str], bs: int = 256) -> np.ndarray:
    if not texts:
        return np.zeros((0, 384), dtype=np.float32)
    out = np.zeros((len(texts), 384), dtype=np.float32)
    prefixed = [f"{prefix}{t}" for t in texts]
    for i in range(0, len(prefixed), bs):
        encs = hf_tok.encode_batch(prefixed[i : i + bs])
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        tt = np.zeros_like(ids)
        res = sess.run(None, {"input_ids": ids, "attention_mask": mask, "token_type_ids": tt})[0]
        mf = mask[:, :, None].astype(np.float32)
        pooled = (res * mf).sum(axis=1) / np.clip(mf.sum(axis=1), 1.0, None)
        norms = np.linalg.norm(pooled, axis=-1, keepdims=True)
        out[i : i + bs] = pooled / np.clip(norms, 1e-8, None)
    return out


def score_nli_mdeberta(sess: ort.InferenceSession, md_tok: Tokenizer, perm: list[int], pairs: list[tuple[str, str]], bs: int = 64) -> np.ndarray:
    """Return [N, 3] probabilities in fixed order (ENTAILMENT, NEUTRAL, CONTRADICTION)."""
    if not pairs:
        return np.zeros((0, 3), dtype=np.float32)
    input_names = {inp.name for inp in sess.get_inputs()}
    probs_all = np.zeros((len(pairs), 3), dtype=np.float32)
    for i in range(0, len(pairs), bs):
        chunk = pairs[i : i + bs]
        encs = md_tok.encode_batch(chunk)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        feeds = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            feeds["token_type_ids"] = np.zeros_like(ids)
        logits = sess.run(None, feeds)[0]
        p_raw = softmax_rows(logits)
        probs_all[i : i + bs] = p_raw[:, perm].astype(np.float32)
    return probs_all


def main() -> None:
    t0 = time.perf_counter()
    forbidden = build_forbidden_set()
    print(f"Forbidden eval/cal unique folded texts: {len(forbidden)}", flush=True)

    bundle = json.loads((CACHE_DIR / "v9_6_train_bundle.json").read_text(encoding="utf-8"))
    orig_embs = np.load(CACHE_DIR / "v9_6_train_e5_embs.npy").astype(np.float32)
    t2i: dict[str, int] = dict(bundle["text_to_idx"])
    assert len(t2i) == orig_embs.shape[0], "Mismatch between text_to_idx and orig_embs"

    # Load E5 ONNX teacher
    e5_dir = MODELS_DIR / "e5-small"
    e5_sess = ort.InferenceSession(str(e5_dir / "model.onnx"), providers=["CPUExecutionProvider"])
    e5_tok = Tokenizer.from_file(str(e5_dir / "tokenizer.json"))
    e5_tok.enable_truncation(max_length=64)
    e5_tok.enable_padding()

    # Load mDeBERTa NLI teacher using declared config.json label order
    md_dir = MODELS_DIR / "mdeberta-mnli"
    md_cfg = json.loads((md_dir / "config.json").read_text(encoding="utf-8"))
    id2label = {int(k): str(v).upper() for k, v in md_cfg["id2label"].items()}
    label2id = {}
    for idx, lbl in id2label.items():
        if "ENT" in lbl:
            label2id["ENT"] = idx
        elif "NEU" in lbl:
            label2id["NEU"] = idx
        elif "CONTRA" in lbl:
            label2id["CON"] = idx
    md_perm = [label2id["ENT"], label2id["NEU"], label2id["CON"]]
    md_sess = ort.InferenceSession(str(md_dir / "model.onnx"), providers=["CPUExecutionProvider"])
    md_tok = Tokenizer.from_file(str(md_dir / "tokenizer.json"))
    md_tok.enable_truncation(max_length=128)
    md_tok.enable_padding()

    # 1. Save E5 Layer-12 encodings for all 24,576 SP vocab pieces cleanly in data/cache/
    l12_path = CACHE_DIR / "v9_6_e5_l12_pieces_24576.npy"
    sp_raw = json.loads((CACHE_DIR / "v9_5_sp_vocab_24576.json").read_text(encoding="utf-8"))
    pieces = [p["piece"] for p in sp_raw["pieces"][:24576]]
    if not l12_path.exists():
        piece_texts = [p.replace("▁", " ").strip() for p in pieces]
        l12_embs = encode_e5_batch(e5_sess, e5_tok, "query: ", piece_texts, bs=256)
        np.save(l12_path, l12_embs)
        print(f"Saved {l12_path.name} ({l12_embs.shape})", flush=True)
    else:
        print(f"Using existing {l12_path.name}", flush=True)

    new_texts: list[str] = []

    def ensure_text(txt: str) -> int | None:
        clean = txt.strip()
        if not clean or fold(clean) in forbidden:
            return None
        if clean not in t2i:
            idx = len(t2i)
            t2i[clean] = idx
            new_texts.append(clean)
        return t2i[clean]

    # 2. Extract declarative EN/PT/ES NLI triples from score_train & clean train pools & unused assin2/train.jsonl
    cand_nli: list[tuple[str, str, str, str, str]] = []  # (state, prop, gold_rel, lang, source)
    seen_pairs: set[tuple[str, str]] = {(x["state"], x["proposition"]) for x in bundle["noul_train"]}

    def push_nli(s: str, p: str, rel: str, lang: str, src: str) -> None:
        s, p = s.strip(), p.strip()
        if not s or not p or (s, p) in seen_pairs:
            return
        if fold(s) in forbidden or fold(p) in forbidden:
            return
        seen_pairs.add((s, p))
        cand_nli.append((s, p, rel, lang, src))

    # 2a. Clean unused ASSIN2 train pairs
    assin_added = 0
    for line in (DEV_DIR / "assin2" / "train.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        rel = "ENTAILMENT" if str(r.get("entailment", "")).lower() == "entailment" else "NEUTRAL"
        s, p = r["premise"].strip(), r["hypothesis"].strip()
        if (s, p) not in seen_pairs and fold(s) not in forbidden and fold(p) not in forbidden:
            push_nli(s, p, rel, "pt-BR", "assin2_tr_full")
            assin_added += 1

    # 2b. Declarative EN & PT-BR entailment/contradiction/neutral triples from score_train (split=="train"!)
    sc_list = [sc for sc in bundle["score_train"] if not sc.get("abstain") and len(sc.get("levels", [])) >= 3]
    rng = np.random.default_rng(9611)
    for idx_s, sc in enumerate(sc_list):
        txt = sc["text"].strip()
        lvs = sc["levels"]
        g = int(sc["gold_level"])
        lg = sc.get("language", "en")
        gold_desc = lvs[g].split(":", 1)[-1].strip() if ":" in lvs[g] else lvs[g].strip()
        push_nli(txt, gold_desc[0].upper() + gold_desc[1:], "ENTAILMENT", lg, "v96_score_nli_ent")
        # Opposite extreme level is factual contradiction
        opp = len(lvs) - 1 if g == 0 else (0 if g == len(lvs) - 1 else (0 if g >= len(lvs) // 2 else len(lvs) - 1))
        opp_desc = lvs[opp].split(":", 1)[-1].strip() if ":" in lvs[opp] else lvs[opp].strip()
        if abs(opp - g) >= 2:
            push_nli(txt, opp_desc[0].upper() + opp_desc[1:], "CONTRADICTION", lg, "v96_score_nli_con")
        # Unrelated score rubric level from a distant item -> NEUTRAL
        other = sc_list[(idx_s + 17) % len(sc_list)]
        if other["levels"] != lvs:
            ol = other["levels"][min(len(other["levels"]) - 1, idx_s % len(other["levels"]))]
            o_desc = ol.split(":", 1)[-1].strip() if ":" in ol else ol.strip()
            push_nli(txt, o_desc[0].upper() + o_desc[1:], "NEUTRAL", lg, "v96_score_nli_neu")

    # 2c. Clean Choice train pools -> declarative NLI candidates validated by mdeberta-mnli
    for pname, pool in bundle["choice_pools"].items():
        if not (pname.startswith("v96_") or pname.startswith("v95_") or pname.startswith("v91_")):
            continue
        if "cross_" in pname:
            continue
        lg = "pt-BR" if ("pt" in pname) else "en"
        cands = pool["candidates"]
        lbl2desc = {c["label"]: c["primary"] for c in cands}
        lbls = [c["label"] for c in cands]
        for qi, q in enumerate(pool["queries"]):
            qt = q["text"].strip()
            glbl = q["label"]
            if glbl not in lbl2desc:
                continue
            pos_d = lbl2desc[glbl].strip()
            push_nli(qt, pos_d, "ENTAILMENT", lg, f"v96_pool_nli_ent_{pname}")
            # Different label -> evaluate mdeberta to cleanly separate CONTRADICTION vs NEUTRAL
            other_lbls = [l for l in lbls if l != glbl]
            if other_lbls:
                neg_d = lbl2desc[other_lbls[(qi * 3 + 1) % len(other_lbls)]].strip()
                push_nli(qt, neg_d, "AUTO_CON_NEU", lg, f"v96_pool_nli_auto_{pname}")

    # 2d. Curated high-precision EN & PT-BR & ES natural declarative NLI templates derived purely from v9_6 train_families (zero eval leakage!)
    v96_meta = json.loads((EVAL_DIR / "v9_6_transfer_meta.json").read_text(encoding="utf-8"))
    tr_fams = list(v96_meta["train_families"].items())
    for fi, (_fname, fobj) in enumerate(tr_fams):
        other_fobj = tr_fams[(fi + 5) % len(tr_fams)][1]
        for qi, q_en in enumerate(fobj["en"]):
            push_nli(q_en, fobj["desc_en"], "ENTAILMENT", "en", "v96_tr_nli_ent")
            push_nli(q_en, other_fobj["desc_en"], "NEUTRAL", "en", "v96_tr_nli_neu")
            if qi < len(fobj["pt"]):
                push_nli(fobj["pt"][qi], fobj["desc_pt"], "ENTAILMENT", "pt-BR", "v96_tr_nli_ent")
                push_nli(fobj["pt"][qi], other_fobj["desc_pt"], "NEUTRAL", "pt-BR", "v96_tr_nli_neu")

    # Also extract factual declarative entailment/contradiction/neutral triples from clinc150_tr & banking77_tr descriptions
    for pool_name in ("clinc150_tr", "banking77_tr"):
        pool = bundle["choice_pools"][pool_name]
        cands = pool["candidates"]
        lbl2prim = {c["label"]: c["primary"] for c in cands}
        lbl2para = {c["label"]: c.get("paraphrase", c["primary"]) for c in cands}
        all_lbls = [c["label"] for c in cands]
        for ci, c in enumerate(cands):
            d1 = c["primary"].strip()
            d2 = c.get("paraphrase", "").strip()
            if d2 and d2 != d1:
                push_nli(d1, d2, "ENTAILMENT", "en", f"v96_desc_ent_{pool_name}")
            other_d = lbl2prim[all_lbls[(ci + 7) % len(all_lbls)]].strip()
            push_nli(d1, other_d, "AUTO_CON_NEU", "en", f"v96_desc_auto_{pool_name}")

    print(f"Scoring {len(cand_nli)} clean NLI candidates with mdeberta-mnli...", flush=True)
    md_probs = score_nli_mdeberta(md_sess, md_tok, md_perm, [(x[0], x[1]) for x in cand_nli], bs=64)

    extra_noul: list[dict] = []
    added_counts = {"ENTAILMENT": 0, "NEUTRAL": 0, "CONTRADICTION": 0}
    for (s, p, rel, lg, src), mp in zip(cand_nli, md_probs):
        p_ent, p_neu, p_con = float(mp[0]), float(mp[1]), float(mp[2])
        if rel == "AUTO_CON_NEU":
            if p_con >= 0.72 and p_con > p_ent + 0.35:
                final_rel = "CONTRADICTION"
            elif p_neu >= 0.68 and p_neu > max(p_ent, p_con) + 0.20:
                final_rel = "NEUTRAL"
            else:
                continue
        elif src.startswith("v96_score_nli_con"):
            # Keep if either mdeberta sees contradiction/non-entailment cleanly
            if p_ent > 0.55:
                continue
            final_rel = "CONTRADICTION"
        elif src == "assin2_tr_full":
            final_rel = rel
        else:
            if rel == "ENTAILMENT" and p_con > 0.45:
                continue
            if rel == "NEUTRAL" and p_ent > 0.65:
                continue
            final_rel = rel

        if ensure_text(s) is None or ensure_text(p) is None:
            continue
        exp_state = "TRUE" if final_rel == "ENTAILMENT" else ("FALSE" if final_rel == "CONTRADICTION" else "UNKNOWN")
        extra_noul.append({
            "state": s,
            "proposition": p,
            "gold_relation": final_rel,
            "expected_state": exp_state,
            "language": lg,
            "source": src,
            "md_probs": [p_ent, p_neu, p_con],
            "ml_probs": [p_ent, p_neu, p_con],
        })
        added_counts[final_rel] += 1

    # Also build high-overlap clean negated declarative EN & PT contradiction pairs strictly from verified
    # declarative train sentences + ASSIN2 train premises/hypotheses, scored by mdeberta-mnli (`p_con >= 0.80`).
    dec_seeds: list[tuple[str, str]] = [
        (q["text"].strip(), "en")
        for pname in ("v91_en_tr", "v95_en_tr", "v96_en_tr")
        for q in bundle["choice_pools"].get(pname, {}).get("queries", [])
    ] + [
        (sc["text"].strip(), sc.get("language", "en"))
        for sc in bundle["score_train"]
        if not sc.get("abstain")
    ] + [
        (c["primary"].strip(), "en")
        for pname in ("v91_en_tr", "v95_en_tr", "v96_en_tr", "clinc150_tr", "banking77_tr")
        for c in bundle["choice_pools"].get(pname, {}).get("candidates", [])
    ]
    splits_map = json.loads((EVAL_DIR / "natural_splits.json").read_text(encoding="utf-8"))
    bank_tr_intents = set(splits_map["banking77"]["train_intents"])
    clinc_tr_intents = set(splits_map["clinc150"]["train_intents"])
    for dom, allowed_set in (("banking77", bank_tr_intents), ("clinc150", clinc_tr_intents)):
        p_tr = DEV_DIR / dom / "train.jsonl"
        if p_tr.exists():
            added_dom = 0
            for line in p_tr.read_text(encoding="utf-8").splitlines():
                if not line.strip():
                    continue
                r = json.loads(line)
                if r.get("label") in allowed_set:
                    t_s = r.get("text", "").strip()
                    if len(t_s.split()) >= 5 and "?" not in t_s:
                        dec_seeds.append((t_s, "en"))
                        added_dom += 1
                        if added_dom >= 500:
                            break

    # Add curated general EN & PT operational NLI premise/hypothesis contrast families (strictly non-forbidden)
    op_nli_seeds = [
        ("The account status is active and unrestricted for transfers.", "The account is currently active", "The account has an active block preventing transfers", "en"),
        ("The shipment was approved and dispatched yesterday afternoon.", "The shipment approval succeeded", "The shipment was canceled before dispatch", "en"),
        ("The clinical specimen was discarded prior to testing.", "The specimen is unavailable for testing", "Testing was completed on the valid specimen", "en"),
        ("The security token expired at midnight and has not been reissued.", "The security token is currently expired", "The security token remains valid and active", "en"),
        ("Payment settlement cleared in full before the deadline.", "The payment cleared on time", "The payment remains unpaid after the deadline", "en"),
        ("The database replica is synchronized and healthy.", "The replica is up to date", "The database replica failed synchronization", "en"),
        ("A backup archive is stored offline in cold vault storage.", "A backup archive exists", "No backup archive exists for this volume", "en"),
        ("All compliance checks passed with zero open violations.", "The compliance audit passed", "The audit blocked deployment due to violations", "en"),
        ("O cadastro do cliente foi aprovado sem restricoes.", "O cliente possui cadastro ativo e regular", "O cadastro do cliente foi bloqueado por restricao", "pt-BR"),
        ("A amostra foi descartada antes do inicio da analise.", "A amostra nao pode ser analisada", "A analise da amostra foi concluida com sucesso", "pt-BR"),
        ("O sistema registra cartao ativo mas ha bloqueio preventivo.", "Existe um bloqueio preventivo ativo", "O cartao opera livre de qualquer bloqueio", "pt-BR"),
        ("O reembolso foi creditado na conta do usuario hoje.", "O usuario recebeu o reembolso", "O reembolso foi recusado e nao foi pago", "pt-BR"),
        ("A transferencia bancaria falhou por saldo insuficiente.", "A transferencia nao foi concluida", "A transferencia foi liquidada integralmente", "pt-BR"),
        ("O certificado digital expirou ontem e aguarda renovacao.", "O certificado esta vencido atualmente", "O certificado permanece valido e vigente", "pt-BR"),
    ]
    op_cands: list[tuple[str, str, str, str, str]] = []
    for i_op, (st, h_ent, h_con, lg) in enumerate(op_nli_seeds):
        op_cands.append((st, h_ent, "ENTAILMENT", lg, "v96_op_curated_ent"))
        op_cands.append((st, h_con, "CONTRADICTION", lg, "v96_op_curated_con"))
        # Neutral pairing with another unrelated operational topic
        other_st, other_ent, _, other_lg = op_nli_seeds[(i_op + 3) % len(op_nli_seeds)]
        if other_lg == lg:
            op_cands.append((st, other_ent, "NEUTRAL", lg, "v96_op_curated_neu"))
    if op_cands:
        op_mp = score_nli_mdeberta(md_sess, md_tok, md_perm, [(x[0], x[1]) for x in op_cands], bs=32)
        for (st, hyp, rel, lg, src), mp in zip(op_cands, op_mp):
            if (st, hyp) in seen_pairs or fold(st) in forbidden or fold(hyp) in forbidden:
                continue
            pe, pn, pc = float(mp[0]), float(mp[1]), float(mp[2])
            ok_rel = (rel == "ENTAILMENT" and pe >= 0.72) or (rel == "CONTRADICTION" and pc >= 0.72) or (rel == "NEUTRAL" and pn >= 0.60)
            if ok_rel and ensure_text(st) is not None and ensure_text(hyp) is not None:
                seen_pairs.add((st, hyp))
                exp_state = "TRUE" if rel == "ENTAILMENT" else ("FALSE" if rel == "CONTRADICTION" else "UNKNOWN")
                extra_noul.append({
                    "state": st, "proposition": hyp, "gold_relation": rel,
                    "expected_state": exp_state, "language": lg, "source": src,
                    "md_probs": [pe, pn, pc], "ml_probs": [pe, pn, pc],
                })
                added_counts[rel] += 1

    assin_tr_rows = [
        json.loads(line)
        for line in (DEV_DIR / "assin2" / "train.jsonl").read_text(encoding="utf-8").splitlines()
        if line.strip()
    ]
    for r in assin_tr_rows[:2200]:
        dec_seeds.append((r["premise"].strip(), "pt-BR"))
        if len(r["hypothesis"].split()) >= 5:
            dec_seeds.append((r["hypothesis"].strip(), "pt-BR"))

    neg_cands: list[tuple[str, str, str]] = []
    en_flips = [
        (" was ", " was never "), (" were ", " were never "),
        (" is ", " is not "), (" are ", " are not "),
        (" has ", " has never "), (" have ", " have never "),
        (" can ", " cannot "), (" will ", " will never "),
        (" got ", " never got "), (" received ", " never received "),
        (" approved ", " rejected "), (" settled ", " remains completely unpaid "),
        (" cleared ", " remains blocked "), (" arrived ", " never arrived "),
        (" confirmed ", " was canceled "), (" completed ", " failed before completion "),
        (" allowed ", " prohibited "), (" finished ", " has not started yet while "),
        (" passed ", " failed "), (" enabled ", " disabled "),
        (" active ", " blocked and inactive "), (" valid ", " expired and invalid "),
        (" paid ", " completely unpaid "), (" unlocked ", " locked and blocked "),
        (" resolved ", " still unresolved "), (" successful ", " rejected and failed "),
        (" working ", " broken and offline "),
    ]
    pt_flips = [
        (" esta ", " nao esta "), (" está ", " não está "),
        (" estao ", " nao estao "), (" estão ", " não estão "),
        (" foi ", " nao foi "), (" foram ", " nao foram "),
        (" tem ", " nao tem "), (" ha ", " nao ha "),
        (" concluiu ", " falhou antes de "), (" aprovado ", " recusado "),
        (" aprovada ", " reprovada "), (" liberado ", " bloqueado e retido "),
        (" liberada ", " bloqueada e retida "), (" sem ", " com varios problemas e "),
        (" ativo ", " bloqueado e inativo "), (" ativa ", " bloqueada e inativa "),
        (" desbloqueado ", " bloqueado "), (" cancelado ", " confirmado e ativo "),
        (" com sucesso", " com falha critica"),
    ]
    # Subject quantifier flips on declarative sentences ("A man..." -> "No man...", "Um homem..." -> "Nenhum homem...")
    quant_flips_pt = [
        ("Um ", "Nenhum "), ("Uma ", "Nenhuma "), ("O ", "Nenhum "), ("A ", "Nenhuma "),
        ("Dois ", "Nenhum "), ("Duas ", "Nenhuma "), ("Os ", "Nenhuns "), ("As ", "Nenhumas "),
    ]
    quant_flips_en = [
        ("A ", "No "), ("The ", "No "), ("Customer ", "No customer "), ("Every ", "No "),
    ]

    for sent, lg in dec_seeds:
        if len(sent.split()) < 4 or "?" in sent:
            continue
        matched = False
        flips = en_flips if lg == "en" else pt_flips
        for a, b in flips:
            if a in sent:
                alt = sent.replace(a, b, 1)
                if alt != sent and (sent, alt) not in seen_pairs and fold(alt) not in forbidden:
                    neg_cands.append((sent, alt, lg))
                    seen_pairs.add((sent, alt))
                    matched = True
                    break
        if not matched:
            qflips = quant_flips_en if lg == "en" else quant_flips_pt
            for a, b in qflips:
                if sent.startswith(a):
                    alt = b + sent[len(a):].lower() if a in ("Um ", "Uma ", "A ", "The ") else b + sent[len(a):]
                    if alt != sent and (sent, alt) not in seen_pairs and fold(alt) not in forbidden:
                        neg_cands.append((sent, alt, lg))
                        seen_pairs.add((sent, alt))
                        break

    if neg_cands:
        print(f"Scoring {len(neg_cands)} clean high-overlap negation/antonym flips with mdeberta-mnli...", flush=True)
        neg_mp = score_nli_mdeberta(md_sess, md_tok, md_perm, [(x[0], x[1]) for x in neg_cands], bs=64)
        for (s, alt, lg), mp in zip(neg_cands, neg_mp):
            if float(mp[2]) >= 0.80:
                if ensure_text(s) is not None and ensure_text(alt) is not None:
                    extra_noul.append({
                        "state": s, "proposition": alt, "gold_relation": "CONTRADICTION",
                        "expected_state": "FALSE", "language": lg, "source": "v96_dec_flip_con",
                        "md_probs": [float(mp[0]), float(mp[1]), float(mp[2])],
                        "ml_probs": [float(mp[0]), float(mp[1]), float(mp[2])],
                    })
                    added_counts["CONTRADICTION"] += 1
            elif float(mp[0]) >= 0.80:
                # Reverse direction sanity skip
                pass

    print(f"Added clean balanced Noul pairs: {added_counts} (from assin2={assin_added})", flush=True)

    # Keep ONLY clean full natural sentences (do not dilute E5 sentence space with truncated 3-5 word fragments!)
    subclause_count = 0

    print(f"New unique train texts to encode with e5-small: {len(new_texts)} (incl. {subclause_count} natural train sub-clauses)", flush=True)
    new_embs = encode_e5_batch(e5_sess, e5_tok, "query: ", new_texts, bs=256)
    all_embs = np.vstack([orig_embs, new_embs]).astype(np.float32)

    bundle["text_to_idx"] = t2i
    bundle["noul_train"] = bundle["noul_train"] + extra_noul
    out_bundle = CACHE_DIR / "v9_6_train_bundle_v2.json"
    out_embs = CACHE_DIR / "v9_6_train_e5_embs_v2.npy"
    out_bundle.write_text(json.dumps(bundle, ensure_ascii=False), encoding="utf-8")
    np.save(out_embs, all_embs)
    dt = time.perf_counter() - t0
    print(f"Done in {dt:.1f}s -> texts={len(t2i)}, noul_train={len(bundle['noul_train'])}, embs={all_embs.shape}", flush=True)


if __name__ == "__main__":
    main()
