# ALR V5 Report — External Benchmarks, Evaluation Isolation, Supervised Semantics & ASSIN 2

**Date**: 2026-11-28  
**Scope**: Validation-split measurements only. External `final_test` partitions remain isolated under `sealed_final_eval::FinalEvalHandle` outside the development workspace and were not used for model selection or tuning.

---

## 1. Imported External Benchmarks & Provenance (§5)

Dataset manager: [`external_datasets.rs`](file:///D:/herd/alr/crates/alr-models/src/external_datasets.rs) | CLI: `alr datasets {list,inspect,download,import,verify}`  
All raw archives were verified against pinned SHA-256 digests and byte sizes in [`data/datasets/manifests/`](file:///D:/herd/alr/data/datasets/manifests/):

| Dataset | Upstream Source & Pinned Revision | License | Verified Raw Files | Dev Export Splits (`train` / `cal` / `val`) | Sealed Final Split | Language |
|---|---|---|---|---:|---:|---|
| **Banking77** | `PolyAI-LDN/task-specific-datasets` `@57ec275d` | `CC-BY-4.0` | `train.csv` (`839,073 B`), `test.csv` (`239,961 B`), `categories.json` (`2,036 B`) | `6,967 / 1,464 / 1,572` | `3,080` (`isolated`) | `en` |
| **CLINC150** | `clinc/oos-eval` `@828f8093` | `CC-BY-3.0` | `data_full.json` (`2,495,390 B`), `domains.json` (`3,818 B`) | `15,100 / 1,550 / 1,550` (`15k+100`, `1.5k+50`, `1.5k+50`) | `5,500` (`isolated`) | `en` |
| **ASSIN 2** | STIL-2019 / TFDS XML URLs | `academic-research-unspecified` | `train.xml` (`1,505,084 B`), `validation.xml` (`115,698 B`), `test.xml` (`492,864 B`) | `5,498 / 1,002 / 500` | `2,448` (`isolated`) | `pt-BR` |

*Limitation disclosed*: Pretrained public encoders (`e5-small`, `minilmv2-l6-mnli`) may have seen public web paraphrases overlapping public benchmark domains. External evaluation reflects reproducible public-benchmark generalization rather than blind proprietary novelty.

---

## 2. Structural Evaluation Isolation (§6)

Development runners only receive [`DevDatasetBundle`](file:///D:/herd/alr/crates/alr-models/src/external_datasets.rs#L150) or [`Assin2DevBundle`](file:///D:/herd/alr/crates/alr-models/src/external_datasets.rs#L229), which lack any field, path, or method to read `final_test`. Verified by [`v5_dataset_isolation_tests.rs`](file:///D:/herd/alr/crates/alr-models/tests/v5_dataset_isolation_tests.rs) (3/3 passing):
- `DevDatasetBundle` errors if `final_test.jsonl`, `test.jsonl`, `test.csv`, or `test.xml` appears inside `data/datasets/dev_export/`.
- `FinalEvalHandle::open` refuses any root directory containing `dev_export`.
- `unlabeled_intent_inputs` and `unlabeled_assin2_inputs` omit ground-truth labels, entailment classes, and similarity targets.
- Cached E5 vectors (`e5_small_dev_cache.json`) store `id -> Vec<f32>` only (`labels` absent) keyed to `split_sha256`.
- `kit-jev-v2` legacy `sealed_final` partition is marked **spent** and skipped by all development runners (`if partition == "sealed_final" { continue; }`).

---

## 3. Multi-Seed Baselines B0–B9 & Learning Curves (§7, §10)

Protocol: [`baselines-protocol.json`](file:///D:/herd/alr/data/audit/v5/baselines-protocol.json) (5 seeds `[11, 23, 37, 53, 71]`, SHA-256 deterministic balanced subsets)  
Runner: [`v5_intent_suite.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_intent_suite.rs) | Audit: [`v5-baselines-curves.json`](file:///D:/herd/alr/data/audit/v5/v5-baselines-curves.json)

### 3.1 Banking77 (77 Intents, `val = 1,572`, Min Support = `24`/class)

Zero-shot (`0` labeled examples): `B0_uniform = 1.59%`, `B1_lexical_choice = 35.11%` (Macro F1 `0.341`), `B4_e5_zero_shot = 51.02%` (F1 `0.496`).

| Strategy | 1-shot (`77`) | 3-shot (`231`) | 5-shot (`385`) | 10-shot (`770`) | 20-shot (`1,540`) | 24-shot (`1,848`) | Full Train (`6,967`) | Head p50 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `B0_majority` | 1.59% | 1.59% | 1.59% | 1.59% | 1.59% | 1.59% | — | 1 µs |
| `B2_word_tfidf_logreg` | 21.76% | 37.43% | 46.69% | 59.61% | 71.35% | 73.27% | **87.47%** (F1 `0.869`) | 20 µs |
| `B3_char_ngram_logreg` | 31.79% | 50.01% | 58.63% | 68.18% | 76.74% | 78.19% | **87.21%** (F1 `0.872`) | 36 µs |
| `B5_e5_knn` (`k=5`) | 38.08% | 54.82% | 61.55% | 71.93% | 79.71% | 81.64% | — | 166 µs |
| `B6_e5_centroid` | 38.08% | **59.11%** | **66.92%** | **73.26%** | 77.06% | 77.77% | — | 24 µs |
| `B7_e5_logreg` | 31.83% | 53.68% | 57.11% | 73.13% | **80.61%** | **82.74%** | **89.76%** (F1 `0.892`) | 13 µs |
| `B8_prototype_learner` | 25.78% | 43.69% | 52.65% | 63.88% | 72.49% | 74.07% | — | 107 µs |
| `B9_validated_skill` (`>=0.80` gate) | 0.00% (`0/77`) | 0.66% (`1.2/77`) | 4.53% (`5.2/77`) | 11.88% (`12.6/77`) | 24.63% (`25.2/77`) | 25.41% (`25.6/77`, cov `32.8%`) | — | — |

### 3.2 CLINC150 (150 Intents Across 10 Domains + 50 OOS Validation Queries)

Zero-shot (`0` labeled examples): `B0_uniform = 0.67%` (OOS FAR `100%`), `B1_lexical_choice = 41.73%` (OOS FAR `100%`), `B4_e5_zero_shot = 63.07%` (OOS FAR `100%`).

| Strategy | 1-shot (`150`) | 5-shot (`750`) | 10-shot (`1,500`) | 20-shot (`3,000`) | 50-shot (`7,500`) | 100-shot (`15,000`) | OOS FAR @ 100-shot |
|---|---:|---:|---:|---:|---:|---:|---:|
| `B2_word_tfidf_logreg` | 29.33% | 58.91% | 71.20% | 79.81% | 86.21% | **90.00%** (Full `90.33%`) | 100.0% |
| `B3_char_ngram_logreg` | 43.29% | 67.36% | 75.95% | 81.71% | 86.05% | **89.01%** (Full `89.27%`) | 100.0% |
| `B5_e5_knn` | 57.79% | 76.56% | 82.21% | 86.51% | 89.81% | 92.07% | 100.0% |
| `B6_e5_centroid` | 57.79% | **85.33%** | **89.35%** | 91.68% | 92.73% | 93.00% | 100.0% |
| `B7_e5_logreg` | **60.23%** | 83.09% | 89.04% | **92.48%** | **95.15%** | **96.19%** (Full `96.20%`) | 100.0% |
| `B8_prototype_learner` | 33.17% | 62.56% | 72.27% | 78.44% | 82.95% | 85.27% | 90.0% |
| `B9_validated_skill` (`>=0.80` gate) | 3.00% | 24.23% | 40.88% | 55.13% | 66.16% | 68.47% (`116.0/150`, decided prec **`87.4%`**, cov `78.3%`) | **72.0%** |

---

## 4. Supervised Semantic Experiments A–D (§8)

Audit artifact: [`v5-semantic-ablations.json`](file:///D:/herd/alr/data/audit/v5/v5-semantic-ablations.json)

- **Exp A (k-NN with abstention gates)**: Without abstention, `k = 5` wins (`90.14%` on Banking77, `92.07%` on CLINC150 at `1.0–2.6 ms` search time). Enforcing `min_sim=0.83, min_margin=0.10` drops CLINC150 OOS false acceptance from **`100% -> 54%–56%`** at `95–96%` in-scope coverage (`89.7%–90.3%` ID accuracy).
- **Exp B (Multi-Prototype)**: Splitting classes up to `k=2..3` (`merge_cos=0.94`) beats single centroid (`80.53% -> 81.11%` on Banking77; `93.00% -> 93.33%` on CLINC150) at `28–96 µs`.
- **Exp C (Convex Linear vs 1-Layer MLP)**: Convex L2 multinomial logistic regression (`C = 16.0`) over frozen `e5-small` reaches **`91.41%` on Banking77** and **`96.93%` on CLINC150** (`0.2956` NLL), while fixed-LR 1-layer MLP (`hidden=128`) undertrained (`46.95%` Banking77; collapsed to `0.67%` on 150-class CLINC150).
- **Exp D (Feature-Family Ablation & Hybrid)**:
  - Banking77: `word_only = 87.53%`, `char_only = 87.28%`, `word+char = 88.87%`, `word+char+masked+numeric = 89.50%`, `e5_dense_only = 89.76%`, **`hybrid(E5 + Sparse, alpha=0.2) = 92.43%` (F1 `0.9240`)**.
  - CLINC150: `char_only = 89.40%`, `word_only = 90.27%`, `word+char = 91.13%`, `word+char+masked+numeric = 92.00%`, `e5_dense_only = 96.20%`, **`hybrid(E5 + Sparse, alpha=0.1) = 96.67%` (F1 `0.9662`)**.

---

## 5. ASSIN 2 Portuguese & Kit-JEV Noul Task Routing (§13)

Runner: [`v5_noul_assin2.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_noul_assin2.rs) | Audit: [`v5-noul-assin2.json`](file:///D:/herd/alr/data/audit/v5/v5-noul-assin2.json)

### 5.1 ASSIN 2 Brazilian Portuguese (`Entailment` vs `None`, zero synthetic contradictions)

| Strategy | Val Acc (`n=500`) | Aff. Precision | F1 | ROC AUC | Median Latency |
|---|---:|---:|---:|---:|---:|
| Lexical Jaccard Overlap (cal-tuned cutoff) | 72.00% | 69.6% | — | 0.785 | 2 µs |
| `e5-small` Cosine Zero-Shot | 68.40% | 61.3% | 0.760 | 0.898 | — |
| `minilmv2-l6-mnli` ONNX NLI (`raw >= 0.5`) | 80.40% | 76.6% | 0.817 | 0.890 | 5.45 ms |
| Supervised `E5-Pair LogReg` (`769d`, train 134 ms) | 86.40% | 83.0% | 0.871 | 0.942 | — |
| **Supervised `NoulBinaryDomainClassifier` (ours, `0` ONNX)** | **87.80%** | **84.4%** | **0.884** | **0.951** | **189 µs** |

For **ASSIN 2 Semantic Similarity (`1.0 .. 5.0`)**, rescaled `e5-small` cosine reached **Pearson `r = 0.793`**, **Spearman `rho = 0.764`**, and **MAE = `0.451`** (`trained_e5_pair_regression`: `r = 0.783`, `rho = 0.758`, `MAE = 0.648`).

### 5.2 Kit-JEV Noul Task Routing & Formulations (`615` checks, `sealed_final` excluded)

- **V4 field-omission delta confirmed**: Full lexical inputs (`proposition` + `criteria` intact) decided **`475/615` (`77.24%`)** vs **`468/615` (`76.10%`)** when omitting those fields (`7` check difference).
- **Per-task-type lexical breakdown** ([`noul_router.rs`](file:///D:/herd/alr/crates/alr-models/src/noul_router.rs)): `authorization_risk` (`n=39`) achieved `100.0%` affirmative precision (`AUC 0.926`), and `textual_entailment` (`n=163`) reached `AUC 0.723`; by contrast `numeric_predicate` (`n=190`, `AUC 0.510`) and `general_policy` (`n=57`, `AUC 0.476`) confirm deterministic numeric/temporal evaluators and trained policy rules must be separated from generic text matching.
- **Hypothesis formulations with `minilmv2-l6-mnli`** across all 615 checks remained weak (`raw 55.3%` / `AUC 0.574`, `declarative 56.9%` / `AUC 0.562`, `spo 53.0%` / `AUC 0.581`, `multi_clause 57.4%` / `AUC 0.562`, `pos_neg_pair 27.2%` / `AUC 0.557`), while **`TaskRoutedHybrid` on `Val+Holdout (199 checks)` improved accuracy from `42.7%` -> `60.8%` and AUC from `0.487` -> `0.613`**.
