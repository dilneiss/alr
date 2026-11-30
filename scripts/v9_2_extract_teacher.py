"""Extract expanded EN/PT-BR teacher initialization & listwise supervision for V9.2.

Reads STRICTLY `train` splits (and sha256 deny-hashes of ASSIN2 calibration/validation
to enforce zero overlap leakage). Writes exclusively to `data/datasets/dev_export/v9_2_cache/`.
"""

from __future__ import annotations

import hashlib
import json
import re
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
V9 = ROOT / "data" / "eval" / "v9"
OUT_CACHE = DEV / "v9_2_cache"

PT_EN_ALLOWED_EXTRA = set("áàâãéêíóôõúüç")

STOP_WORDS = {
    "the", "a", "an", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were",
    "be", "been", "being", "has", "have", "had", "that", "this", "it", "its", "with", "my", "me",
    "i", "you", "your", "we", "our", "they", "their", "them", "she", "he", "his", "her", "as",
    "by", "at", "from", "about", "into", "if", "when", "where", "how", "what", "which", "who",
    "why", "would", "could", "should", "can", "will", "just", "here", "there", "please", "pls",
    "o", "os", "um", "uma", "uns", "umas", "de", "da", "do", "das", "dos", "em", "na", "no",
    "nas", "nos", "para", "pra", "por", "e", "ou", "com", "meu", "minha", "meus", "minhas",
    "seu", "sua", "que", "se", "como", "onde", "qual", "quais", "quem", "isso", "isto", "esse",
    "essa", "este", "esta", "eu", "voce", "ele", "ela", "foi", "sao", "ser", "ter",
    "estao", "muito",
}


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower()) if not unicodedata.combining(c)
    )


def norm_hash(s: str) -> str:
    return hashlib.sha256(fold_text(s.strip()).encode("utf-8")).hexdigest()[:16]


def stem_en_pt_v92(token: str) -> str:
    """Matches Rust `stem_en_pt_v92` in `semantic_compiler.rs`."""
    if len(token) <= 3:
        return token
    for suffix, repl in [
        ("ments", ""),
        ("mento", ""),
        ("mente", ""),
        ("ations", "at"),
        ("ation", "at"),
        ("ando", "ar"),
        ("endo", "er"),
        ("indo", "ir"),
        ("coes", "cao"),
        ("soes", "sao"),
        ("toes", "tao"),
        ("loes", "lao"),
        ("roes", "rao"),
        ("aes", "ao"),
        ("gens", "gem"),
        ("vens", "vem"),
        ("ais", "al"),
        ("eis", "el"),
        ("ois", "ol"),
        ("ings", ""),
        ("ing", ""),
        ("ies", "y"),
        ("ied", "y"),
        ("ches", "ch"),
        ("shes", "sh"),
        ("sses", "ss"),
        ("xes", "x"),
        ("ado", ""),
        ("ada", ""),
        ("ido", ""),
        ("ida", ""),
        ("ed", ""),
        ("ly", ""),
    ]:
        if token.endswith(suffix) and len(token) - len(suffix) + len(repl) >= 3:
            return token[: len(token) - len(suffix)] + repl
    if (
        len(token) >= 4
        and token.endswith("s")
        and not token.endswith(("ss", "is", "us"))
        and token not in {"pais", "mes", "yes", "his", "has", "was", "does", "goes"}
    ):
        return token[:-1]
    return token


def is_en_pt_latin(s: str) -> bool:
    for ch in s.lower():
        if "a" <= ch <= "z":
            continue
        if ch in PT_EN_ALLOWED_EXTRA:
            continue
        return False
    return True


def is_pt_morph_cue(raw_lower: str, folded: str) -> bool:
    if any(ch in raw_lower for ch in PT_EN_ALLOWED_EXTRA):
        return True
    return folded.endswith((
        "cao", "coes", "sao", "soes", "mente", "agem", "agens", "eiro", "eira",
        "mento", "mentos", "dor", "dora", "aria", "vel", "veis", "oso", "osa",
        "ada", "ido", "nho", "nha", "lh", "ncia", "ismo",
    ))


def read_jsonl(path: Path) -> list[dict]:
    with path.open(encoding="utf-8") as f:
        return [json.loads(line) for line in f if line.strip()]


def load_e5_session(slug: str = "e5-small"):
    d = ROOT / "models" / "semantic" / slug
    manifest = json.loads((d / "manifest.json").read_text(encoding="utf-8"))
    for item in manifest["files"]:
        p = d / item["path"]
        assert p.stat().st_size == item["bytes"], f"size mismatch for {p}"
        assert hashlib.sha256(p.read_bytes()).hexdigest() == item["sha256"], f"sha mismatch {p}"
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 6
    opts.inter_op_num_threads = 1
    sess = ort.InferenceSession(
        str(d / "model.onnx"), sess_options=opts, providers=["CPUExecutionProvider"]
    )
    tok = Tokenizer.from_file(str(d / "tokenizer.json"))
    tok.enable_truncation(max_length=96)
    tok.enable_padding(pad_id=1, pad_token="<pad>")
    input_names = [x.name for x in sess.get_inputs()]
    return sess, tok, input_names, manifest


def encode_e5_sentences(
    sess, tok, input_names, texts: list[str], prefix: str = "passage: ", batch_size: int = 64
) -> np.ndarray:
    vecs = []
    for i in range(0, len(texts), batch_size):
        batch = [prefix + t for t in texts[i : i + batch_size]]
        encs = tok.encode_batch(batch)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        hidden = sess.run(None, ins)[0]
        pooled = (hidden * mask[:, :, None]).sum(axis=1) / np.maximum(
            mask.sum(axis=1, keepdims=True), 1
        )
        pooled = pooled / np.maximum(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-10)
        vecs.append(pooled.astype(np.float32))
    return np.concatenate(vecs, axis=0) if vecs else np.zeros((0, 384), dtype=np.float32)


def accumulate_contextual_tokens(
    sess, tok, input_names, texts: list[str], prefix: str = "passage: ", batch_size: int = 64
) -> dict[str, np.ndarray]:
    sums: dict[str, np.ndarray] = {}
    prefix_len = len(prefix)
    for i in range(0, len(texts), batch_size):
        raw_batch = texts[i : i + batch_size]
        batch = [prefix + t for t in raw_batch]
        encs = tok.encode_batch(batch)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in input_names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        hidden = sess.run(None, ins)[0]

        for b_idx, enc in enumerate(encs):
            full_str = batch[b_idx]
            offsets = enc.offsets
            att = enc.attention_mask
            word_acc: dict[tuple[int, int], list[np.ndarray]] = {}
            spans = [
                (m.start(), m.end(), m.group(0))
                for m in re.finditer(r"[^\W_]+", full_str[prefix_len:])
            ]
            span_idx = 0
            for t_idx in range(len(offsets)):
                if att[t_idx] == 0:
                    continue
                s0, s1 = offsets[t_idx]
                if s1 <= prefix_len or s0 == s1:
                    continue
                rel0 = s0 - prefix_len
                while span_idx < len(spans) and spans[span_idx][1] <= rel0:
                    span_idx += 1
                if span_idx < len(spans) and spans[span_idx][0] < (s1 - prefix_len):
                    sp = spans[span_idx]
                    word_acc.setdefault((sp[0], sp[1]), []).append(hidden[b_idx, t_idx])
            for (sp0, sp1), arrs in word_acc.items():
                w_raw = full_str[prefix_len + sp0 : prefix_len + sp1]
                wf = fold_text(w_raw)
                if len(wf) < 2 or not wf.isascii() or wf in STOP_WORDS:
                    continue
                vec = np.mean(arrs, axis=0)
                nrm = np.linalg.norm(vec)
                if nrm <= 1e-8:
                    continue
                vec = (vec / nrm).astype(np.float32)
                for key in (wf, stem_en_pt_v92(wf)):
                    if len(key) < 2:
                        continue
                    if key not in sums:
                        sums[key] = vec.copy()
                    else:
                        sums[key] += vec
    out = {}
    for k, s in sums.items():
        nrm = np.linalg.norm(s)
        if nrm > 1e-8:
            out[k] = (s / nrm).astype(np.float32)
    return out


def main() -> None:
    t0 = time.perf_counter()
    OUT_CACHE.mkdir(parents=True, exist_ok=True)
    splits = json.loads((V9 / "natural_splits.json").read_text(encoding="utf-8"))
    bank_descs = json.loads((V9 / "banking77_descriptions.json").read_text(encoding="utf-8"))
    clinc_descs = json.loads((V9 / "clinc150_descriptions.json").read_text(encoding="utf-8"))

    # Build strict sha256 deny-list from ASSIN2 calibration + validation texts so
    # ASSIN2 train rows NEVER overlap validation or calibration premises/hypotheses.
    assin_deny_hashes: set[str] = set()
    for fname in ("validation.jsonl", "calibration.jsonl"):
        for r in read_jsonl(DEV / "assin2" / fname):
            assin_deny_hashes.add(norm_hash(r["premise"]))
            assin_deny_hashes.add(norm_hash(r["hypothesis"]))

    b_tr_intents = set(splits["banking77"]["train_intents"])
    c_tr_intents = set(splits["clinc150"]["train_intents"])
    b_tr_rows = [
        r for r in read_jsonl(DEV / "banking77" / "train.jsonl") if r["label"] in b_tr_intents
    ]
    c_tr_rows = [
        r
        for r in read_jsonl(DEV / "clinc150" / "train.jsonl")
        if r.get("is_oos") or r["label"] in c_tr_intents
    ]
    assin_tr_all = read_jsonl(DEV / "assin2" / "train.jsonl")
    assin_tr = [
        r
        for r in assin_tr_all
        if norm_hash(r["premise"]) not in assin_deny_hashes
        and norm_hash(r["hypothesis"]) not in assin_deny_hashes
    ]

    v9_tr = [r for r in read_jsonl(V9 / "v9_bilingual_suite.jsonl") if r["split"] == "train"]
    v91_tr = [r for r in read_jsonl(V9 / "v9_1_bilingual_suite.jsonl") if r["split"] == "train"]
    v92_tr = [r for r in read_jsonl(V9 / "v9_2_untouched_suite.jsonl") if r["split"] == "train"]
    all_bi_tr = v9_tr + v91_tr + v92_tr

    en_texts: list[str] = []
    pt_texts: list[str] = []
    word_surfaces: dict[str, str] = {}
    word_freq: Counter[str] = Counter()
    bigram_freq: Counter[tuple[str, str]] = Counter()
    bigram_surfaces: dict[tuple[str, str], str] = {}

    def ingest_text(text: str, weight: int = 1) -> None:
        raw_words = [
            w.strip("'")
            for w in re.split(r"[^\w']+", text.lower())
            if len(w.strip("'")) >= 2
        ]
        prev_stem = None
        prev_raw = None
        for rw in raw_words:
            fw = fold_text(rw)
            if len(fw) < 2 or not fw.isascii() or not any(ch.isalpha() for ch in fw):
                continue
            word_freq[fw] += weight
            word_surfaces.setdefault(fw, rw)
            st = stem_en_pt_v92(fw)
            if len(st) >= 3:
                word_freq[st] += weight
                word_surfaces.setdefault(st, st)
            if fw not in STOP_WORDS:
                if prev_stem is not None:
                    pair = (prev_stem, st)
                    bigram_freq[pair] += weight
                    bigram_surfaces.setdefault(pair, f"{prev_raw} {rw}")
                prev_stem = st
                prev_raw = rw
            else:
                prev_stem = None
                prev_raw = None

    for r in b_tr_rows:
        en_texts.append(r["text"])
        ingest_text(r["text"], weight=2)
    for lbl in b_tr_intents:
        for k in ("primary", "paraphrase"):
            en_texts.append(bank_descs[lbl][k])
            ingest_text(bank_descs[lbl][k], weight=4)

    for r in c_tr_rows:
        en_texts.append(r["text"])
        ingest_text(r["text"], weight=2)
    for lbl in c_tr_intents:
        for k in ("primary", "paraphrase"):
            en_texts.append(clinc_descs[lbl][k])
            ingest_text(clinc_descs[lbl][k], weight=4)

    for r in assin_tr:
        pt_texts.append(r["premise"])
        pt_texts.append(r["hypothesis"])
        ingest_text(r["premise"], weight=2)
        ingest_text(r["hypothesis"], weight=2)

    for r in all_bi_tr:
        if r["language"] == "en":
            en_texts.append(r["text"])
        else:
            pt_texts.append(r["text"])
        ingest_text(r["text"], weight=4)
        if r.get("description"):
            ingest_text(r["description"], weight=5)
        if r.get("alt_description"):
            ingest_text(r["alt_description"], weight=4)

    en_uniq = list(dict.fromkeys(en_texts))
    pt_uniq = list(dict.fromkeys(pt_texts))
    en_pass = en_uniq[:3600] + [r["text"] for r in all_bi_tr if r["language"] == "en"]
    pt_pass = pt_uniq[:3800] + [r["text"] for r in all_bi_tr if r["language"] == "pt-BR"]
    print(f"V9.2 contextual encoder pass: {len(en_pass)} EN, {len(pt_pass)} PT sentences (clean ASSIN2 tr={len(assin_tr)}/{len(assin_tr_all)})")

    sess, tok, input_names, manifest = load_e5_session("e5-small")

    ctx_en = accumulate_contextual_tokens(sess, tok, input_names, en_pass)
    ctx_pt = accumulate_contextual_tokens(sess, tok, input_names, pt_pass)
    print(f"V9.2 contextual tokens: EN={len(ctx_en)}, PT={len(ctx_pt)}")

    n_bal = min(2400, len(en_pass), len(pt_pass))
    pca_en_vecs = encode_e5_sentences(sess, tok, input_names, en_pass[:n_bal], prefix="query: ")
    pca_pt_vecs = encode_e5_sentences(sess, tok, input_names, pt_pass[:n_bal], prefix="query: ")
    bal_mat = np.concatenate([pca_en_vecs, pca_pt_vecs], axis=0).astype(np.float64)
    mean_384 = bal_mat.mean(axis=0)
    centered = bal_mat - mean_384
    _, s_vals, vt = np.linalg.svd(centered, full_matrices=False)
    pca_basis_128x384 = vt[:128, :].astype(np.float32)
    explained = float((s_vals[:128] ** 2).sum() / (s_vals**2).sum())
    print(f"Balanced 50/50 EN/PT PCA-128 explained variance: {explained:.4f}")

    # Build expanded 54,000 multilingual lexicon prioritizing balanced EN + PT-BR coverage.
    raw_tok_json = json.loads(
        (ROOT / "models" / "semantic" / "e5-small" / "tokenizer.json").read_text(encoding="utf-8")
    )
    xlm_vocab = raw_tok_json["model"]["vocab"]
    xlm_pt_words: list[tuple[str, str, float]] = []
    xlm_gen_words: list[tuple[str, str, float]] = []
    xlm_conts: list[tuple[str, str, float]] = []
    seen_xlm: set[str] = set()
    for piece, score in xlm_vocab:
        is_start = piece.startswith("\u2581")
        clean = piece.lstrip("\u2581")
        min_len = 3 if is_start else 2
        if len(clean) < min_len or not clean.isalpha() or not is_en_pt_latin(clean):
            continue
        surf = clean.lower()
        fld = fold_text(surf)
        if len(fld) < min_len or not fld.isascii() or not fld.isalpha():
            continue
        if is_start:
            if fld not in seen_xlm:
                seen_xlm.add(fld)
                if is_pt_morph_cue(surf, fld):
                    xlm_pt_words.append((fld, surf, float(score)))
                else:
                    xlm_gen_words.append((fld, surf, float(score)))
        else:
            ck = f"##{fld}"
            if ck not in seen_xlm:
                seen_xlm.add(ck)
                xlm_conts.append((ck, surf, float(score)))

    xlm_pt_words.sort(key=lambda x: (-x[2], x[0]))
    xlm_gen_words.sort(key=lambda x: (-x[2], x[0]))
    xlm_conts.sort(key=lambda x: (-x[2], x[0]))

    vocab_surface: dict[str, str] = {}
    for w, _ in word_freq.most_common(18_000):
        vocab_surface.setdefault(w, word_surfaces[w])
    # First guarantee strong PT-BR coverage from clean XLM-R Portuguese vocabulary, then broad EN/general Latin.
    for fk, surf, _ in xlm_pt_words:
        if len(vocab_surface) >= 27_000:
            break
        vocab_surface.setdefault(fk, surf)
    for fk, surf, _ in xlm_gen_words:
        if len(vocab_surface) >= 44_500:
            break
        vocab_surface.setdefault(fk, surf)
    for fk, surf, _ in xlm_conts[:4_500]:
        if len(vocab_surface) >= 49_000:
            break
        vocab_surface.setdefault(fk, surf)
    for pair, cnt in bigram_freq.most_common(5_500):
        if len(vocab_surface) >= 54_000:
            break
        if cnt >= 2:
            bkey = f"bi:{pair[0]}_{pair[1]}"
            vocab_surface.setdefault(bkey, bigram_surfaces[pair])

    sorted_keys = sorted(vocab_surface.keys())
    print(
        f"Total clean V9.2 lexicon size: {len(sorted_keys)} "
        f"(train={len([w for w in word_freq])}, pt_xlm={len(xlm_pt_words)}, gen_xlm={len(xlm_gen_words)})"
    )

    surf_list = [vocab_surface[k] for k in sorted_keys]
    iso_vecs = encode_e5_sentences(sess, tok, input_names, surf_list, prefix="passage: ", batch_size=128)

    blended_384 = np.zeros_like(iso_vecs)
    for idx, k in enumerate(sorted_keys):
        v_iso = iso_vecs[idx]
        c_vecs = []
        if k in ctx_en:
            c_vecs.append(ctx_en[k])
        if k in ctx_pt:
            c_vecs.append(ctx_pt[k])
        if c_vecs:
            v_ctx = np.mean(c_vecs, axis=0)
            v_ctx /= max(np.linalg.norm(v_ctx), 1e-9)
            v = 0.72 * v_ctx + 0.28 * v_iso
        else:
            v = v_iso
        blended_384[idx] = v / max(np.linalg.norm(v), 1e-9)

    vocab_vecs_128 = (blended_384 - mean_384.astype(np.float32)) @ pca_basis_128x384.T
    norms = np.maximum(np.linalg.norm(vocab_vecs_128, axis=1, keepdims=True), 1e-9)
    vocab_vecs_128 = (vocab_vecs_128 / norms).astype(np.float32)

    init_payload = {
        "schema": 2,
        "model_id": manifest["slug"],
        "balanced_pca_explained_var": explained,
        "raw_dim": 384,
        "pca_dim": 128,
        "mean_384": mean_384.astype(np.float32).tolist(),
        "pca_basis_128x384": pca_basis_128x384.reshape(-1).tolist(),
        "vocab": sorted_keys,
        "vocab_vecs_128": vocab_vecs_128.reshape(-1).tolist(),
    }
    init_path = OUT_CACHE / "v9_2_teacher_init_128.json"
    init_path.write_text(json.dumps(init_payload), encoding="utf-8")

    # Dense target vectors & listwise teacher sims strictly over TRAIN items.
    desc_texts: set[str] = set()
    for lbl in b_tr_intents:
        desc_texts.add(bank_descs[lbl]["primary"])
        desc_texts.add(bank_descs[lbl]["paraphrase"])
    for lbl in c_tr_intents:
        desc_texts.add(clinc_descs[lbl]["primary"])
        desc_texts.add(clinc_descs[lbl]["paraphrase"])
    v9_meta = json.loads((V9 / "v9_bilingual_suite_meta.json").read_text(encoding="utf-8"))
    v91_meta = json.loads((V9 / "v9_1_bilingual_meta.json").read_text(encoding="utf-8"))
    v92_meta = json.loads((V9 / "v9_2_untouched_meta.json").read_text(encoding="utf-8"))
    for fam_spec in (
        list(v9_meta["train_families"].values())
        + list(v91_meta["train_families"].values())
        + list(v92_meta["train_families"].values())
    ):
        for k in ("desc_en", "alt_en", "desc_pt", "alt_pt"):
            if fam_spec.get(k):
                desc_texts.add(fam_spec[k])

    desc_list = sorted(desc_texts)
    desc_vecs_384 = encode_e5_sentences(sess, tok, input_names, desc_list, prefix="passage: ")
    b_vecs_cache = json.loads((DEV / "banking77" / "e5_small_dev_cache.json").read_text(encoding="utf-8"))["vectors"]
    c_vecs_cache = json.loads((DEV / "clinc150" / "e5_small_dev_cache.json").read_text(encoding="utf-8"))["vectors"]

    clean_assin_sample = assin_tr[:1600]
    train_q_texts = sorted({r["text"] for r in all_bi_tr} | {r["premise"] for r in clean_assin_sample})
    train_q_vecs_384 = encode_e5_sentences(sess, tok, input_names, train_q_texts, prefix="query: ")
    extra_q_map = dict(zip(train_q_texts, train_q_vecs_384))
    extra_h_list = sorted({r["hypothesis"] for r in clean_assin_sample})
    extra_h_vecs = encode_e5_sentences(sess, tok, input_names, extra_h_list, prefix="passage: ")
    extra_p_map = dict(zip(desc_list, desc_vecs_384))
    for h_t, h_v in zip(extra_h_list, extra_h_vecs):
        extra_p_map[h_t] = h_v

    b_list = sorted(b_tr_intents)
    c_list = sorted(c_tr_intents)

    def proj128(vec384: np.ndarray) -> list[float]:
        v = (vec384.astype(np.float32) - mean_384.astype(np.float32)) @ pca_basis_128x384.T
        nrm = float(np.linalg.norm(v))
        if nrm > 1e-9:
            v = v / nrm
        return [round(float(x), 5) for x in v]

    train_text_vecs_128: dict[str, list[float]] = {}
    for t, v in extra_q_map.items():
        train_text_vecs_128[t] = proj128(v)
    for t, v in extra_p_map.items():
        train_text_vecs_128[t] = proj128(v)
    for r in b_tr_rows:
        if r["id"] in b_vecs_cache:
            train_text_vecs_128[r["text"]] = proj128(np.asarray(b_vecs_cache[r["id"]]))
    for r in c_tr_rows:
        if r["id"] in c_vecs_cache:
            train_text_vecs_128[r["text"]] = proj128(np.asarray(c_vecs_cache[r["id"]]))

    b_pri_mat = np.stack([extra_p_map[bank_descs[l]["primary"]] for l in b_list])
    b_par_mat = np.stack([extra_p_map[bank_descs[l]["paraphrase"]] for l in b_list])
    c_pri_mat = np.stack([extra_p_map[clinc_descs[l]["primary"]] for l in c_list])
    c_par_mat = np.stack([extra_p_map[clinc_descs[l]["paraphrase"]] for l in c_list])

    b_row_sims: dict[str, list[float]] = {}
    for r in b_tr_rows:
        if r["id"] in b_vecs_cache:
            qv = np.asarray(b_vecs_cache[r["id"]], dtype=np.float32)
            sims = 0.7 * (b_pri_mat @ qv) + 0.3 * (b_par_mat @ qv)
            b_row_sims[r["id"]] = [round(float(x), 4) for x in sims]

    c_row_sims: dict[str, list[float]] = {}
    for r in c_tr_rows:
        if not r.get("is_oos") and r["id"] in c_vecs_cache:
            qv = np.asarray(c_vecs_cache[r["id"]], dtype=np.float32)
            sims = 0.7 * (c_pri_mat @ qv) + 0.3 * (c_par_mat @ qv)
            c_row_sims[r["id"]] = [round(float(x), 4) for x in sims]

    # Collect MiniLMv2-L6-MNLI probabilities honoring config.json id2label={0:entail,1:neutral,2:contra}.
    nli_d = ROOT / "models" / "semantic" / "minilmv2-l6-mnli"
    nli_cfg = json.loads((nli_d / "config.json").read_text(encoding="utf-8"))
    lbl2id = nli_cfg["label2id"]
    idx_ent = int(lbl2id["entailment"])
    idx_neu = int(lbl2id["neutral"])
    idx_con = int(lbl2id["contradiction"])
    nli_sess = ort.InferenceSession(str(nli_d / "model.onnx"), providers=["CPUExecutionProvider"])
    nli_tok = Tokenizer.from_file(str(nli_d / "tokenizer.json"))
    nli_tok.enable_truncation(max_length=96)
    nli_tok.enable_padding(pad_id=1, pad_token="<pad>")

    nli_pairs: list[tuple[str, str]] = []
    nli_meta: list[tuple[str, int]] = []
    fam_lookup = {
        **v9_meta["train_families"],
        **v91_meta["train_families"],
        **v92_meta["train_families"],
    }
    for r in all_bi_tr:
        if r["label"] == "__missing__":
            continue
        fam_spec = fam_lookup.get(r["family"])
        if not fam_spec:
            continue
        pos_desc = fam_spec["desc_en"] if r["language"] == "en" else fam_spec["desc_pt"]
        nli_pairs.append((r["text"], pos_desc))
        nli_meta.append((r["id"], 1))
    for r in clean_assin_sample[:1000]:
        nli_pairs.append((r["premise"], r["hypothesis"]))
        nli_meta.append((r["id"], 1 if r["entailment"] == "entailment" else 0))

    nli_probs = []
    nli_in_names = [x.name for x in nli_sess.get_inputs()]
    for i in range(0, len(nli_pairs), 64):
        batch = nli_pairs[i : i + 64]
        encs = nli_tok.encode_batch(batch)
        ids = np.array([e.ids for e in encs], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encs], dtype=np.int64)
        ins = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in nli_in_names:
            ins["token_type_ids"] = np.array([e.type_ids for e in encs], dtype=np.int64)
        logits = nli_sess.run(None, ins)[0]
        nli_probs.append(softmax(logits, axis=1))
    nli_mat = np.concatenate(nli_probs, axis=0) if nli_probs else np.zeros((0, 3))

    nli_map = {}
    for (pair_id, lbl), p_row in zip(nli_meta, nli_mat):
        nli_map[pair_id] = {
            "entailment": float(p_row[idx_ent]),
            "neutral": float(p_row[idx_neu]),
            "contradiction": float(p_row[idx_con]),
            "gold_entail": int(lbl),
        }

    supervision = {
        "schema": 3,
        "text_vecs_128": train_text_vecs_128,
        "b77_train_intents": b_list,
        "b77_train_e5_sims": b_row_sims,
        "clinc_train_intents": c_list,
        "clinc_train_e5_sims": c_row_sims,
        "nli_pair_scores": nli_map,
        "clean_assin2_train_ids": [r["id"] for r in clean_assin_sample],
        "elapsed_seconds": time.perf_counter() - t0,
    }
    sup_path = OUT_CACHE / "v9_2_train_supervision.json"
    sup_path.write_text(json.dumps(supervision), encoding="utf-8")

    prov = {
        "schema_version": 1,
        "teacher_init_path": str(init_path.relative_to(ROOT)).replace("\\", "/"),
        "supervision_path": str(sup_path.relative_to(ROOT)).replace("\\", "/"),
        "vocab_size": len(sorted_keys),
        "pca_dim": 128,
        "balanced_pca_explained_var": explained,
        "assin2_train_total": len(assin_tr_all),
        "assin2_train_clean_used": len(assin_tr),
        "assin2_train_excluded_val_cal_overlap": len(assin_tr_all) - len(assin_tr),
        "b77_train_e5_rows": len(b_row_sims),
        "clinc_train_e5_rows": len(c_row_sims),
        "dense_target_vecs": len(train_text_vecs_128),
        "nli_pairs": len(nli_map),
        "eval_or_sealed_reads": 0,
        "elapsed_seconds": time.perf_counter() - t0,
    }
    (OUT_CACHE / "leakage_provenance.json").write_text(json.dumps(prov, indent=2), encoding="utf-8")
    print(
        f"Saved V9.2 teacher assets in {OUT_CACHE} ({len(sorted_keys)} vocab, "
        f"{len(train_text_vecs_128)} dense vecs, {len(b_row_sims)}+{len(c_row_sims)} E5 soft sims) "
        f"in {time.perf_counter()-t0:.1f}s"
    )


if __name__ == "__main__":
    main()
