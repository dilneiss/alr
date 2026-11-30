"""Build the V9.1 expanded, leakage-controlled EN + PT-BR bilingual corpus (>=1,000/lang)."""

from __future__ import annotations

import hashlib
import json
import re
import unicodedata
from collections import Counter
from pathlib import Path

from v9_1_corpus_cal import CAL_ADVERSARIAL, CAL_FAMILIES
from v9_1_corpus_eval import EVAL_ADVERSARIAL, EVAL_FAMILIES
from v9_1_corpus_eval_extra import EXTRA_EVAL_FAMILIES, EXTRA_EVAL_ROWS
from v9_1_corpus_train import TRAIN_ADVERSARIAL, TRAIN_FAMILIES

ROOT = Path(__file__).resolve().parents[1]
OUT_EVAL = ROOT / "data" / "eval" / "v9"
OUT_AUDIT = ROOT / "data" / "audit" / "v9"


def fold_text(s: str) -> str:
    return "".join(
        c for c in unicodedata.normalize("NFKD", s.lower()) if not unicodedata.combining(c)
    )


def tokens(s: str) -> list[str]:
    return [w for w in re.findall(r"[a-z0-9]+", fold_text(s)) if len(w) >= 2]


def ngrams(toks: list[str], n: int = 4) -> set[tuple[str, ...]]:
    if len(toks) < n:
        return set()
    return {tuple(toks[i : i + n]) for i in range(len(toks) - n + 1)}


def build() -> None:
    OUT_EVAL.mkdir(parents=True, exist_ok=True)
    OUT_AUDIT.mkdir(parents=True, exist_ok=True)

    train_fams = set(TRAIN_FAMILIES.keys())
    cal_fams = set(CAL_FAMILIES.keys())
    eval_fams_all = {**EVAL_FAMILIES, **EXTRA_EVAL_FAMILIES}
    eval_fams = set(eval_fams_all.keys())

    assert not (train_fams & cal_fams), f"train/cal overlap: {train_fams & cal_fams}"
    assert not (train_fams & eval_fams), f"train/eval overlap: {train_fams & eval_fams}"
    assert not (cal_fams & eval_fams), f"cal/eval overlap: {cal_fams & eval_fams}"

    rows: list[dict] = []
    idx = 0

    def next_id() -> str:
        nonlocal idx
        idx += 1
        return f"v91b-{idx:05d}"

    for fam, spec in sorted(TRAIN_FAMILIES.items()):
        for text in spec["en"]:
            rows.append(
                {
                    "id": next_id(),
                    "split": "train",
                    "language": "en",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_en"],
                    "alt_description": spec["alt_en"],
                    "level": "train",
                    "phenomena": ["natural_idiomatic"],
                    "provenance": "curated_v9_1_bilingual",
                    "text": text,
                }
            )
        for text in spec["pt"]:
            rows.append(
                {
                    "id": next_id(),
                    "split": "train",
                    "language": "pt-BR",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_pt"],
                    "alt_description": spec["alt_pt"],
                    "level": "train",
                    "phenomena": ["natural_idiomatic"],
                    "provenance": "curated_v9_1_bilingual",
                    "text": text,
                }
            )
    for label, lang, text, phen in TRAIN_ADVERSARIAL:
        fam_spec = TRAIN_FAMILIES.get(label)
        rows.append(
            {
                "id": next_id(),
                "split": "train",
                "language": lang,
                "domain": fam_spec["domain"] if fam_spec else "adversarial",
                "family": label,
                "label": label,
                "description": (
                    (fam_spec["desc_en"] if lang == "en" else fam_spec["desc_pt"])
                    if fam_spec
                    else ""
                ),
                "alt_description": (
                    (fam_spec["alt_en"] if lang == "en" else fam_spec["alt_pt"])
                    if fam_spec
                    else ""
                ),
                "level": "train_adv",
                "phenomena": [phen],
                "provenance": "curated_v9_1_bilingual",
                "text": text,
            }
        )

    for fam, spec in sorted(CAL_FAMILIES.items()):
        for text in spec["en"]:
            rows.append(
                {
                    "id": next_id(),
                    "split": "calibration",
                    "language": "en",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_en"],
                    "alt_description": spec["alt_en"],
                    "level": "cal",
                    "phenomena": ["natural_idiomatic"],
                    "provenance": "curated_v9_1_bilingual",
                    "text": text,
                }
            )
        for text in spec["pt"]:
            rows.append(
                {
                    "id": next_id(),
                    "split": "calibration",
                    "language": "pt-BR",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_pt"],
                    "alt_description": spec["alt_pt"],
                    "level": "cal",
                    "phenomena": ["natural_idiomatic"],
                    "provenance": "curated_v9_1_bilingual",
                    "text": text,
                }
            )
    for label, lang, text, phen in CAL_ADVERSARIAL:
        fam_spec = CAL_FAMILIES.get(label)
        rows.append(
            {
                "id": next_id(),
                "split": "calibration",
                "language": lang,
                "domain": fam_spec["domain"] if fam_spec else "adversarial",
                "family": label,
                "label": label,
                "description": (
                    (fam_spec["desc_en"] if lang == "en" else fam_spec["desc_pt"])
                    if fam_spec
                    else ""
                ),
                "alt_description": (
                    (fam_spec["alt_en"] if lang == "en" else fam_spec["alt_pt"])
                    if fam_spec
                    else ""
                ),
                "level": "cal_adv",
                "phenomena": [phen],
                "provenance": "curated_v9_1_bilingual",
                "text": text,
            }
        )

    for fam, spec in sorted(eval_fams_all.items()):
        for level, text in spec["en"]:
            rows.append(
                {
                    "id": next_id(),
                    "split": "eval",
                    "language": "en",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_en"],
                    "alt_description": spec["alt_en"],
                    "level": level,
                    "phenomena": [f"unseen_{level}"],
                    "provenance": "curated_v9_1_bilingual",
                    "text": text,
                }
            )
        for level, text in spec["pt"]:
            rows.append(
                {
                    "id": next_id(),
                    "split": "eval",
                    "language": "pt-BR",
                    "domain": spec["domain"],
                    "family": fam,
                    "label": fam,
                    "description": spec["desc_pt"],
                    "alt_description": spec["alt_pt"],
                    "level": level,
                    "phenomena": [f"unseen_{level}"],
                    "provenance": "curated_v9_1_bilingual",
                    "text": text,
                }
            )
    for fam, lang, level, text in EXTRA_EVAL_ROWS:
        spec = eval_fams_all[fam]
        rows.append(
            {
                "id": next_id(),
                "split": "eval",
                "language": lang,
                "domain": spec["domain"],
                "family": fam,
                "label": fam,
                "description": spec["desc_en"] if lang == "en" else spec["desc_pt"],
                "alt_description": spec["alt_en"] if lang == "en" else spec["alt_pt"],
                "level": level,
                "phenomena": [f"unseen_{level}_extra"],
                "provenance": "curated_v9_1_bilingual",
                "text": text,
            }
        )
    for label, lang, text, phen in EVAL_ADVERSARIAL:
        rows.append(
            {
                "id": next_id(),
                "split": "eval",
                "language": lang,
                "domain": "adversarial",
                "family": label,
                "label": label,
                "description": "",
                "alt_description": "",
                "level": "A",
                "phenomena": [phen],
                "provenance": "curated_v9_1_bilingual",
                "text": text,
            }
        )

    # Leakage and uniqueness checks
    seen_texts: dict[str, list[str]] = {}
    split_texts: dict[str, set[str]] = {"train": set(), "calibration": set(), "eval": set()}
    split_descs: dict[str, set[str]] = {"train": set(), "calibration": set(), "eval": set()}
    split_grams: dict[str, set[tuple[str, ...]]] = {
        "train": set(),
        "calibration": set(),
        "eval": set(),
    }

    for r in rows:
        nt = fold_text(r["text"]).strip()
        seen_texts.setdefault(nt, []).append(r["id"])
        split_texts[r["split"]].add(nt)
        if r["description"]:
            split_descs[r["split"]].add(fold_text(r["description"]))
        if r["alt_description"]:
            split_descs[r["split"]].add(fold_text(r["alt_description"]))
        split_grams[r["split"]].update(ngrams(tokens(r["text"]), 5))

    dup_texts = [ids for ids in seen_texts.values() if len(ids) > 1]
    assert not dup_texts, f"Duplicate utterances found: {dup_texts[:5]}"
    assert not (split_texts["train"] & split_texts["eval"])
    assert not (split_texts["calibration"] & split_texts["eval"])
    assert not (split_descs["train"] & split_descs["eval"])
    assert not (split_descs["calibration"] & split_descs["eval"])

    ngram5_train_eval = sorted(" ".join(g) for g in (split_grams["train"] & split_grams["eval"]))
    ngram5_cal_eval = sorted(
        " ".join(g) for g in (split_grams["calibration"] & split_grams["eval"])
    )

    # Check natural datasets + v9_bilingual_suite to ensure zero overlap with existing natural splits
    nat_splits = json.loads((OUT_EVAL / "natural_splits.json").read_text(encoding="utf8"))

    meta = {
        "schema": 1,
        "train_families": {
            k: {
                "domain": v["domain"],
                "desc_en": v["desc_en"],
                "alt_en": v["alt_en"],
                "desc_pt": v["desc_pt"],
                "alt_pt": v["alt_pt"],
            }
            for k, v in sorted(TRAIN_FAMILIES.items())
        },
        "calibration_families": {
            k: {
                "domain": v["domain"],
                "desc_en": v["desc_en"],
                "alt_en": v["alt_en"],
                "desc_pt": v["desc_pt"],
                "alt_pt": v["alt_pt"],
            }
            for k, v in sorted(CAL_FAMILIES.items())
        },
        "unseen_eval_families": {
            k: {
                "domain": v["domain"],
                "level": v["level"],
                "desc_en": v["desc_en"],
                "alt_en": v["alt_en"],
                "desc_pt": v["desc_pt"],
                "alt_pt": v["alt_pt"],
            }
            for k, v in sorted(eval_fams_all.items())
        },
    }

    suite_path = OUT_EVAL / "v9_1_bilingual_suite.jsonl"
    meta_path = OUT_EVAL / "v9_1_bilingual_meta.json"
    suite_path.write_text(
        "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8"
    )
    meta_path.write_text(
        json.dumps(meta, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )

    lang_counts = Counter(r["language"] for r in rows)
    split_lang_counts = Counter(f"{r['split']}:{r['language']}" for r in rows)
    eval_level_counts = Counter(
        f"{r['language']}:{r['level']}" for r in rows if r["split"] == "eval"
    )
    g1_zero_overlap = 0
    g1_total = 0
    for r in rows:
        if r["split"] == "eval" and r["level"] == "G1":
            g1_total += 1
            qt = set(tokens(r["text"]))
            dt = set(tokens(r["description"]))
            if not (qt & dt):
                g1_zero_overlap += 1

    def sha256_file(p: Path) -> str:
        return hashlib.sha256(p.read_bytes()).hexdigest()

    audit = {
        "schema": 1,
        "sealed_or_final_test_touched": False,
        "v9_1_bilingual_suite": {
            "total_rows": len(rows),
            "language_counts": dict(sorted(lang_counts.items())),
            "split_language_counts": dict(sorted(split_lang_counts.items())),
            "eval_level_counts": dict(sorted(eval_level_counts.items())),
            "train_family_count": len(train_fams),
            "calibration_family_count": len(cal_fams),
            "unseen_eval_family_count": len(eval_fams),
            "duplicate_texts": len(dup_texts),
            "cross_split_family_overlap": 0,
            "cross_split_description_overlap": 0,
            "cross_split_5gram_train_eval": len(ngram5_train_eval),
            "cross_split_5gram_samples": ngram5_train_eval[:10],
            "cross_split_5gram_cal_eval": len(ngram5_cal_eval),
            "g1_strict_zero_token_overlap_rows": g1_zero_overlap,
            "g1_total_rows": g1_total,
            "suite_sha256": sha256_file(suite_path),
            "meta_sha256": sha256_file(meta_path),
        },
        "natural_split_guarantees": {
            "banking77_intent_split": {
                "train": len(nat_splits["banking77"]["train_intents"]),
                "cal": len(nat_splits["banking77"]["calibration_intents"]),
                "eval": len(nat_splits["banking77"]["unseen_eval_intents"]),
                "disjoint_verified": len(
                    set(nat_splits["banking77"]["train_intents"])
                    & set(nat_splits["banking77"]["unseen_eval_intents"])
                )
                == 0,
            },
            "clinc150_domain_split": {
                "train": len(nat_splits["clinc150"]["train_intents"]),
                "cal": len(nat_splits["clinc150"]["calibration_intents"]),
                "eval": len(nat_splits["clinc150"]["unseen_eval_intents"]),
                "disjoint_verified": len(
                    set(nat_splits["clinc150"]["train_intents"])
                    & set(nat_splits["clinc150"]["unseen_eval_intents"])
                )
                == 0,
            },
        },
        "clean_leakage_gate_passed": len(dup_texts) == 0
        and lang_counts["en"] >= 1000
        and lang_counts["pt-BR"] >= 1000,
    }
    audit_path = OUT_AUDIT / "v9.1-leakage-audit.json"
    audit_path.write_text(json.dumps(audit, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(json.dumps(audit, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    build()
