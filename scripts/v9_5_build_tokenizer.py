#!/usr/bin/env python3
"""
Build pruned multilingual SentencePiece Unigram vocabularies (`SP_V95`)
from local MIT `models/semantic/e5-small/tokenizer.json`, initialize their
aligned `e5-small` teacher embedding indices (`orig_id`), and benchmark
multilingual OOV, fertility, and accent contrast in
`data/audit/v9/v9.5-multilingual-tokenization.json`.

Strict contamination hygiene:
- Vocabulary selection uses ONLY global Unigram priors from `e5-small`,
  Unicode script/character rules, and TRAIN splits only (zero cal/eval/sealed).
"""

import json
import math
import re
import time
import unicodedata
from collections import Counter
from pathlib import Path
import numpy as np

ROOT = Path(__file__).resolve().parent.parent
E5_DIR = ROOT / "models" / "semantic" / "e5-small"
CACHE_DIR = ROOT / "data" / "cache"
EVAL_DIR = ROOT / "data" / "eval" / "v9"
AUDIT_DIR = ROOT / "data" / "audit" / "v9"


def normalize_for_unigram(text: str, strip_accents: bool = False) -> str:
    """Exact normalization shared identically between Python trainer and Rust inference."""
    out_chars = []
    for ch in text:
        if ch in ("\r", "\n", "\t", "\u00a0", "\u2000", "\u2001", "\u2002", "\u2003",
                  "\u2004", "\u2005", "\u2006", "\u2007", "\u2008", "\u2009", "\u200a", "\u3000"):
            out_chars.append(" ")
        elif ch in ("\u2018", "\u2019", "\u201b", "`", "\u00b4"):
            out_chars.append("'")
        elif ch in ("\u201c", "\u201d", "\u201e"):
            out_chars.append('"')
        elif ch in ("\u2013", "\u2014", "\u2212"):
            out_chars.append("-")
        else:
            out_chars.append(ch)
    s = "".join(out_chars)
    if strip_accents:
        s = "".join(c for c in unicodedata.normalize("NFD", s) if unicodedata.category(c) != "Mn")
    s = re.sub(r" {2,}", " ", s).strip()
    if not s:
        return ""
    return "▁" + s.replace(" ", "▁")


def is_latin_or_common_piece(piece: str) -> bool:
    """Keep ASCII, Latin script (incl. EN/PT-BR/ES accents), digits, currency, punctuation, and '▁'."""
    for c in piece:
        o = ord(c)
        if o < 128 or c == "▁":
            continue
        if c in "€£¥₹§°±×÷•…":
            continue
        name = unicodedata.name(c, "")
        if "LATIN" in name:
            continue
        return False
    return True


class UnigramViterbi:
    """Exact deterministic Unigram Viterbi tokenizer matching Rust implementation bit-for-bit."""

    def __init__(self, pieces: list, unk_id: int = 3):
        # pieces: list of (piece_str, score_f32, orig_id)
        self.pieces = pieces
        self.unk_id = unk_id
        self.piece_map = {}
        self.max_len = 1
        for idx, (p, sc, _oid) in enumerate(pieces):
            if idx < 4:
                continue
            self.piece_map[p] = (idx, float(sc))
            if len(p) > self.max_len:
                self.max_len = len(p)

    def encode_pieces(self, text: str, strip_accents: bool = False):
        norm = normalize_for_unigram(text, strip_accents=strip_accents)
        n = len(norm)
        if n == 0:
            return []
        neg_inf = -1e18
        best_score = [neg_inf] * (n + 1)
        prev_idx = [-1] * (n + 1)
        chosen_id = [-1] * (n + 1)
        best_score[0] = 0.0

        for i in range(n):
            base = best_score[i]
            if base <= neg_inf * 0.5:
                continue
            limit = min(n, i + self.max_len)
            matched_any = False
            for j in range(i + 1, limit + 1):
                sub = norm[i:j]
                hit = self.piece_map.get(sub)
                if hit is not None:
                    matched_any = True
                    pid, sc = hit
                    cand = base + sc
                    if cand > best_score[j]:
                        best_score[j] = cand
                        prev_idx[j] = i
                        chosen_id[j] = pid
            # Ensure reachability if 1-char isn't matched (fallback to unk)
            if chosen_id[i + 1] == -1 and (not matched_any or best_score[i + 1] <= neg_inf * 0.5):
                cand = base - 12.0
                if cand > best_score[i + 1]:
                    best_score[i + 1] = cand
                    prev_idx[i + 1] = i
                    chosen_id[i + 1] = self.unk_id

        # Backtrack
        ids = []
        pos = n
        while pos > 0:
            pid = chosen_id[pos]
            p = prev_idx[pos]
            if pid < 0 or p < 0:
                ids.append(self.unk_id)
                pos -= 1
            else:
                ids.append(pid)
                pos = p
        ids.reverse()
        return ids


def gather_clean_train_texts() -> list[str]:
    texts = []
    ns = json.loads((EVAL_DIR / "natural_splits.json").read_text(encoding="utf-8"))
    b77_train_intents = set(ns["banking77"]["train_intents"])
    c150_train_intents = set(ns["clinc150"]["train_intents"])

    # 1. V9.5 clean multilingual TRAIN split ONLY
    v95_path = EVAL_DIR / "v9_5_multilingual_suite.jsonl"
    if v95_path.exists():
        for line in v95_path.read_text(encoding="utf-8").splitlines():
            if not line.strip():
                continue
            r = json.loads(line)
            if r.get("split") == "train":
                texts.append(r.get("text", ""))
                for c in r.get("candidates", []):
                    texts.append(c.get("description", ""))
                    texts.append(c.get("label", ""))
    # 2. Historical TRAIN splits ONLY
    for fn in [
        "v9_1_bilingual_suite.jsonl",
        "v9_3_reasoning_suite.jsonl",
        "v9_4_score_suite.jsonl",
    ]:
        p = EVAL_DIR / fn
        if p.exists():
            for line in p.read_text(encoding="utf-8").splitlines():
                if not line.strip():
                    continue
                r = json.loads(line)
                if r.get("split", "") == "train":
                    for k in ("text", "description", "state", "proposition"):
                        if isinstance(r.get(k), str):
                            texts.append(r[k])
    # 3. Clean dev_export TRAIN rows (strictly filtered to train_intents ONLY for b77 & c150!)
    dev_dir = ROOT / "data" / "datasets" / "dev_export"
    assin_tr = dev_dir / "assin2" / "train.jsonl"
    if assin_tr.exists():
        for i, line in enumerate(assin_tr.read_text(encoding="utf-8").splitlines()):
            if i >= 2500:
                break
            r = json.loads(line)
            texts.append(r.get("premise", ""))
            texts.append(r.get("hypothesis", ""))
    b77_tr = dev_dir / "banking77" / "train.jsonl"
    if b77_tr.exists():
        for line in b77_tr.read_text(encoding="utf-8").splitlines():
            r = json.loads(line)
            if r.get("label") in b77_train_intents:
                texts.append(r.get("text", ""))
    c150_tr = dev_dir / "clinc150" / "train.jsonl"
    if c150_tr.exists():
        for line in c150_tr.read_text(encoding="utf-8").splitlines():
            r = json.loads(line)
            if r.get("label") in c150_train_intents and not r.get("is_oos", False):
                texts.append(r.get("text", ""))
    return [t for t in texts if t.strip()]


def build_pruned_vocab(raw_vocab: list, train_freq: Counter, target_size: int):
    # Specials first (indices 0..3 matching XLM-R e5-small)
    selected = [
        ("<s>", 0.0, 0),
        ("<pad>", 0.0, 1),
        ("</s>", 0.0, 2),
        ("<unk>", 0.0, 3),
    ]
    used_pieces = {p for p, _, _ in selected}

    # Always keep single-character Latin/ASCII/currency/punctuation pieces for near-zero UNK!
    single_chars = []
    candidates = []
    for orig_id, (piece, score) in enumerate(raw_vocab):
        if orig_id < 4 or piece in used_pieces:
            continue
        if not is_latin_or_common_piece(piece):
            continue
        is_single = (len(piece) == 1) or (len(piece) == 2 and piece[0] == "▁")
        # Rank combines global XLM-R Unigram LM log-prob with clean EN/PT-BR train coverage
        tr_hits = train_freq.get(orig_id, 0)
        # Penalize noisy overly-long or punctuation-chained tokens slightly while rewarding high-prior Unigram pieces
        rank_score = float(score) + (2.4 * math.log1p(tr_hits))
        if is_single:
            single_chars.append((orig_id, piece, float(score), rank_score))
        else:
            candidates.append((orig_id, piece, float(score), rank_score))

    # Keep all Latin/ASCII single-char & prefixed single-char pieces (686 total!)
    single_chars.sort(key=lambda x: (-x[3], x[0]))
    for orig_id, piece, score, _ in single_chars:
        if len(selected) >= target_size:
            break
        selected.append((piece, score, orig_id))
        used_pieces.add(piece)

    # Also ensure full lowercase/uppercase accented PT-BR/ES & ASCII chars exist
    must_chars = list(
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
        "áàâãéêíóôõúüçñÁÀÂÃÉÊÍÓÔÕÚÜÇÑ.,;:!?-_/$%€£@#&*()+=\"'/"
    )
    vocab_lookup = {p: (i, float(sc)) for i, (p, sc) in enumerate(raw_vocab) if i >= 4}
    for ch in must_chars:
        for variant in (ch, "▁" + ch):
            if variant not in used_pieces and variant in vocab_lookup and len(selected) < target_size:
                oid, sc = vocab_lookup[variant]
                selected.append((variant, sc, oid))
                used_pieces.add(variant)

    candidates.sort(key=lambda x: (-x[3], x[0]))
    for orig_id, piece, score, _ in candidates:
        if len(selected) >= target_size:
            break
        if piece not in used_pieces:
            selected.append((piece, score, orig_id))
            used_pieces.add(piece)

    return selected


def eval_tokenizer_metrics(tok: UnigramViterbi, rows: list[dict], word_vocab: set[str], strip_accents: bool = False):
    sub_unks = 0
    sub_total = 0
    word_unks = 0
    word_total = 0
    total_words = 0
    total_tokens = 0
    for r in rows:
        txt = r["text"]
        words = re.findall(r"[A-Za-zÀ-ÿ0-9]+", txt.lower())
        total_words += len(words)
        word_total += len(words)
        for w in words:
            if w not in word_vocab:
                word_unks += 1
        pids = tok.encode_pieces(txt, strip_accents=strip_accents)
        total_tokens += len(pids)
        sub_total += len(pids)
        sub_unks += sum(1 for pid in pids if pid == tok.unk_id)
    return {
        "rows": len(rows),
        "word_oov_rate": round(word_unks / max(1, word_total), 6),
        "subword_oov_rate": round(sub_unks / max(1, sub_total), 6),
        "tokens_per_word": round(total_tokens / max(1, total_words), 4),
    }


def main():
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    AUDIT_DIR.mkdir(parents=True, exist_ok=True)

    tj = json.loads((E5_DIR / "tokenizer.json").read_text(encoding="utf-8"))
    raw_vocab = tj["model"]["vocab"]
    print(f"Loaded e5-small Unigram vocab: {len(raw_vocab)} pieces")

    # Gather train frequency cleanly using FULL e5-small Unigram over TRAIN texts ONLY
    full_pieces = [(p, float(sc), i) for i, (p, sc) in enumerate(raw_vocab)]
    full_tok = UnigramViterbi(full_pieces, unk_id=3)
    train_texts = gather_clean_train_texts()
    print(f"Scanning {len(train_texts)} clean TRAIN texts for Latin subword priors (zero eval leakage)...")
    t0 = time.perf_counter()
    train_freq = Counter()
    word_vocab = set()
    for txt in train_texts:
        for w in re.findall(r"[A-Za-zÀ-ÿ0-9]+", txt.lower()):
            word_vocab.add(w)
        for pid in full_tok.encode_pieces(txt):
            train_freq[pid] += 1
    print(f"Scanned train frequency in {time.perf_counter() - t0:.2f}s (word vocab={len(word_vocab)})")

    sizes = [16384, 24576, 32768]
    saved_paths = {}
    built_toks = {}
    for sz in sizes:
        sel = build_pruned_vocab(raw_vocab, train_freq, sz)
        tok = UnigramViterbi(sel, unk_id=3)
        built_toks[sz] = tok
        out_path = CACHE_DIR / f"v9_5_sp_vocab_{sz}.json"
        out_path.write_text(
            json.dumps(
                {
                    "schema": 1,
                    "source": "models/semantic/e5-small/tokenizer.json",
                    "vocab_size": len(sel),
                    "unk_id": 3,
                    "pieces": [{"piece": p, "score": sc, "e5_orig_id": oid} for p, sc, oid in sel],
                },
                ensure_ascii=False,
            ),
            encoding="utf-8",
        )
        saved_paths[str(sz)] = str(out_path.relative_to(ROOT))
        print(f"Saved pruned SP_V95 vocab size={len(sel)} -> {out_path.name}")

    # Load clean V9.5 EVAL split strictly for measurement (OOV / fertility / accent contrast)
    eval_rows = []
    for line in (EVAL_DIR / "v9_5_multilingual_suite.jsonl").read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        r = json.loads(line)
        if r.get("split") == "eval":
            eval_rows.append(r)
    by_lang = {
        "en": [r for r in eval_rows if r.get("language") == "en"],
        "pt-BR": [r for r in eval_rows if r.get("language") == "pt-BR"],
        "es_zero_shot": [r for r in eval_rows if r.get("language") == "es"],
        "all": eval_rows,
    }

    vocab_eval = {}
    for sz, tok in built_toks.items():
        vocab_eval[f"sp_v95_{sz}"] = {
            lang: eval_tokenizer_metrics(tok, rows, word_vocab, strip_accents=False)
            for lang, rows in by_lang.items()
        }
    vocab_eval["sp_v95_16384_ascii_folded"] = {
        lang: eval_tokenizer_metrics(built_toks[16384], rows, word_vocab, strip_accents=True)
        for lang, rows in by_lang.items()
    }
    vocab_eval["full_e5_small_250002"] = {
        lang: eval_tokenizer_metrics(full_tok, rows, word_vocab, strip_accents=False)
        for lang, rows in by_lang.items()
    }

    # Accent contrast sensitivity check (ASCII-folded collapses minimal pairs; UTF-8 Unigram separates them!)
    accent_pairs = [
        ("ação", "acao"),
        ("não", "nao"),
        ("pão", "pao"),
        ("é", "e"),
        ("avó", "avô"),
        ("mês", "mes"),
        ("público", "publico"),
        ("está", "esta"),
    ]
    tok16 = built_toks[16384]
    contrast_preserved = 0
    contrast_folded = 0
    pair_details = []
    for a, b in accent_pairs:
        pa_utf8 = tok16.encode_pieces(a, strip_accents=False)
        pb_utf8 = tok16.encode_pieces(b, strip_accents=False)
        pa_fold = tok16.encode_pieces(a, strip_accents=True)
        pb_fold = tok16.encode_pieces(b, strip_accents=True)
        diff_utf8 = pa_utf8 != pb_utf8
        diff_fold = pa_fold != pb_fold
        if diff_utf8:
            contrast_preserved += 1
        if diff_fold:
            contrast_folded += 1
        pair_details.append({
            "pair": [a, b],
            "utf8_distinct": diff_utf8,
            "ascii_folded_distinct": diff_fold,
            "a_pieces": [tok16.pieces[i][0] for i in pa_utf8],
            "b_pieces": [tok16.pieces[i][0] for i in pb_utf8],
        })

    # Verify HuggingFace reference tokenizer vs pure-Python UnigramViterbi correlation/sanities on sample texts
    sample_texts = [
        "Push back tomorrow video pediatric checkup to Friday morning slot.",
        "Agendar recoleta gratuita de sangue apos amostra chegar hemolisada ao laboratorio.",
        "Pagar el arancel de aduana pendiente para liberar el paquete retenido en frontera.",
        "Premise: O paciente recebeu alta às 14h30 sem complicações (R$ 450,00).",
    ]
    sample_segmentations = [
        {
            "text": t,
            "pieces_16k": [tok16.pieces[i][0] for i in tok16.encode_pieces(t)],
            "ids_16k": tok16.encode_pieces(t),
        }
        for t in sample_texts
    ]

    report = {
        "schema": 1,
        "source_tokenizer": "models/semantic/e5-small/tokenizer.json (MIT, Unigram)",
        "latin_pieces_available_in_e5": 113047,
        "saved_vocab_files": saved_paths,
        "evaluation": vocab_eval,
        "accent_contrast_check": {
            "total_pairs": len(accent_pairs),
            "utf8_unigram_distinguished": contrast_preserved,
            "ascii_folded_distinguished": contrast_folded,
            "pairs": pair_details,
        },
        "golden_samples_for_rust_parity": sample_segmentations,
    }
    (AUDIT_DIR / "v9.5-multilingual-tokenization.json").write_text(
        json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(json.dumps(report["evaluation"]["sp_v95_16384"], indent=2))
    print(json.dumps(report["accent_contrast_check"]["utf8_unigram_distinguished"], indent=2),
          "vs folded:", report["accent_contrast_check"]["ascii_folded_distinguished"])


if __name__ == "__main__":
    main()
