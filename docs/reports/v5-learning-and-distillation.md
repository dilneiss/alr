# ALR V5 Report — Learning Curves, Supervised Semantics, Distillation & Active Learning

**Date**: 2026-11-28  
**Scope**: Validation-only experiments on Banking77, CLINC150, ASSIN 2, and Kit-JEV (excluding `sealed_final` and external `final_test`).

---

## 1. Core Hypothesis Test

V4 tested whether zero-shot sentence embeddings (`e5-small`) could compare short requests directly against category descriptions (`28.2%` on Kit Choice). V5 tests whether learning a **domain decision boundary** from validated examples and distilling it into compact Rust artifacts generalizes to unseen inputs:

```text
Validated examples -> Learned boundary (E5 / Sparse) -> Compact Rust skill -> Fast unseen inference
```

The external data confirm this hypothesis when teacher signal is strong, and disprove naive few-shot noisy distillation when teacher accuracy is diffuse.

---

## 2. Knowledge Distillation Results (§9)

Runner: [`v5_intent_suite.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_intent_suite.rs) | Audit artifact: [`v5-distillation.json`](file:///D:/herd/alr/data/audit/v5/v5-distillation.json)

All models evaluate unseen `validation` splits (`1,572` rows on Banking77; `1,550` rows including OOS on CLINC150). Both embedding-independent students execute **`0` ONNX encoder calls** at inference time (`p50 = 60–88 µs`).

| Variant | Banking77 Val Acc | CLINC150 ID Val Acc | E5 Calls at Inference | Teacher Agreement | Result |
|---|---:|---:|---:|---:|---|
| 10-shot Teacher (`E5 + LogReg`) | 71.63% | 88.80% | 100% | — | Baseline teacher |
| 10-shot Supervised Lexical (`word+char`, no teacher) | **68.70%** | **76.40%** | 0 | — | Clean 10-shot baseline |
| 10-shot Distilled Embedding-Dependent (`E5 Student`) | **71.69%** | 88.40% | 100% | 88.2% / 93.4% | Matches 10-shot teacher |
| 10-shot Unfiltered Noisy KD (`EmbIndepStudent`) | **61.07%** | **70.13%** | 0 | 63.3% / 70.2% | **Negative (-7.6% / -6.3%)** |
| 10-shot Confidence-Gated KD (`max_p >= 0.45`) | **68.64%** (`0` kept) | **77.07%** (`0` kept) | 0 | — | Abstains on uncertain pool |
| **Full-Train Supervised `word+char` (no teacher, Exp D)** | **88.87%** | **91.13%** | 0 | — | Strong lexical reference |
| Full-Train Teacher (`E5 + LogReg`) | **89.76%** | **96.20%** | 100% | — | High-accuracy teacher |
| **Full-Train Teacher -> `SparseKD` Student (ours)** | **90.71%** | **94.67%** | **0** | **89.8% / 92.6%** | **+1.84% (B77) / +3.54% (CLINC)** |

### Key Conclusions
1. **Negative result preserved honestly**: Distilling an uncertain 10-shot teacher (`71.6%` over 77 classes) with unfiltered soft targets (`T = 2.0`) and hard pseudo-labels over `~6,200` unlabeled utterances degraded the sparse student below 10-shot supervised lexical (`61.07%` vs `68.70%` on Banking77; `70.13%` vs `76.40%` on CLINC150). Under high-cardinality uncertainty, probability mass spreads thinly so soft targets corrupt sparse weights (`0` unlabeled items exceeded `max_p >= 0.45`).
2. **Positive knowledge transfer demonstrated**: Distilling from a **validated full-train E5 teacher** (`89.76%` / `96.20%`) into a pure-Rust **`SparseLinearClassifier` student (`0` ONNX calls at serving time)** lifted zero-encoder accuracy from `88.87% -> 90.71%` on Banking77 (surpassing even the E5 teacher) and from `91.13% -> 94.67%` (+3.54 percentage points) on CLINC150.

---

## 3. Adaptive Inference Cascade (§16)

Runner: [`v5_active_and_cascade.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_active_and_cascade.rs) | Audit artifact: [`v5-adaptive-cascade.json`](file:///D:/herd/alr/data/audit/v5/v5-adaptive-cascade.json)

Thresholds were tuned strictly on held-out `calibration` splits (`fast_conf_gate = 0.45`, CLINC `oos_gate = 0.65`). Simulated ONNX CPU cost uses measured `20.4 ms/text`.

| Dataset | Profile | ID Acc | Coverage | Macro F1 | OOS FAR | E5 Escalation | Head p50 | Est. Mean E2E Latency |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| Banking77 | `minimal` (`PrototypeLearner`) | 82.12% | 100.0% | 0.817 | — | 0.0% | 171 µs | 0.21 ms |
| Banking77 | `fast` (`SparseLinear`) | 89.50% | 100.0% | 0.897 | — | 0.0% | **99 µs** | **0.12 ms** |
| Banking77 | `balanced` | 90.20% | 100.0% | 0.904 | — | **2.80%** (`44/1572`) | 100 µs | 0.69 ms |
| Banking77 | `accurate` (`Hybrid E5+Sparse`) | **93.13%** | 100.0% | 0.931 | — | 100.0% | 140 µs | 20.56 ms |
| Banking77 | `adaptive` | 90.14% | 100.0% | 0.903 | — | **2.99%** (`47/1572`) | 100 µs | 0.73 ms |
| CLINC150 | `minimal` | 85.33% | 100.0% | 0.849 | 100.0% | 0.0% | 240 µs | 0.27 ms |
| CLINC150 | `fast` | 92.00% | 100.0% | 0.919 | 100.0% | 0.0% | 104 µs | 0.12 ms |
| CLINC150 | `balanced` | 95.27% | 100.0% | 0.952 | 100.0% | **20.52%** (`318/1550`) | 117 µs | 4.32 ms |
| CLINC150 | `accurate` | **96.40%** | 100.0% | 0.964 | 100.0% | 100.0% | 180 µs | 20.60 ms |
| CLINC150 | `adaptive` | **94.13%** | 97.47% | 0.952 | **20.0%** | **20.52%** (`318/1550`) | 117 µs | **4.32 ms** |

**Takeaway**: `adaptive` eliminates **`97.0%`** of ONNX encoder calls on Banking77 (`0.73 ms` mean) and **`79.5%`** on CLINC150 while cutting CLINC150 OOS false acceptance from **`100.0% -> 20.0%`**.

---

## 4. Active Learning Query Efficiency (§17)

Runner: [`v5_active_and_cascade.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_active_and_cascade.rs) | Audit artifact: [`v5-active-learning.json`](file:///D:/herd/alr/data/audit/v5/v5-active-learning.json)

Starting from `2` balanced examples/class (`154` on Banking77; `300` on CLINC150), 3 seeds (`11, 23, 37`) queried unlabeled training pools up to `16` examples/class.

| Strategy | Banking77 2-shot | Banking77 16-shot (`1,232`) | CLINC150 2-shot | CLINC150 16-shot (`2,400`) |
|---|---:|---:|---:|---:|
| `random` | 43.8% | 70.8% | 71.0% | **87.1%** |
| `margin` | 43.8% | **76.1%** (**+5.3% vs Random**) | 71.0% | 85.9% |
| `hybrid_uncertainty_diversity` | 43.8% | **75.3%** (**+4.5% vs Random**) | 71.0% | 85.5% |
| `representative_cluster` | 43.8% | 69.9% | 71.0% | 69.3% |
| `diversity` | 43.8% | 69.2% | 71.0% | 71.5% |
| `uncertainty` (raw entropy) | 43.8% | **57.1%** (entropy collapse) | 71.0% | 77.8% |

**Finding**: On imbalanced, fine-grained classes (`Banking77`), `margin` (`+5.3 pts`) and `hybrid_uncertainty_diversity` (`+4.5 pts`) clearly outperform random sampling at 16-shot. Pure `uncertainty` degrades (`57.1%` / `77.8%`) by repeatedly sampling overlapping frontier classes without diversity. When starting from a balanced 2-shot seed and adding an unbalanced active batch (`308`/`600` labels), all strategies exhibit a transient round-2 accuracy dip before recovering by round 4+.

---

## 5. Byte-Bounded Retention & Catastrophic Forgetting (§18)

Implementation: [`learner.rs`](file:///D:/herd/alr/crates/alr-models/src/learner.rs) (`EvictionPolicy::ClassBalancedReservoir`, `max_bytes`, `estimated_bytes()`) | Audit: [`v5-retention.json`](file:///D:/herd/alr/data/audit/v5/v5-retention.json)

| Benchmark | Eviction Policy | Budget | Classes Retained | Validation Acc | Domain-1 Initial -> Final | Bytes Used |
|---|---|---|---:|---:|---:|---:|
| CLINC150 10-domain seq. | `Fifo` | 450 items | 60 / 150 | 26.7% | 80.0% -> **0.0%** | — |
| CLINC150 10-domain seq. | `Lru` | 450 items | 60 / 150 | 26.7% | 80.0% -> **0.0%** | — |
| CLINC150 10-domain seq. | `Reservoir` | 450 items | 135 / 150 | 42.7% | 80.0% -> 32.0% | — |
| CLINC150 10-domain seq. | `Diversity` | 450 items | 144 / 150 | 46.6% | 80.0% -> 33.3% | — |
| CLINC150 10-domain seq. | **`ClassBalancedReservoir`** | 450 items | **150 / 150** | **52.1%** | **80.0% -> 62.0%** | — |
| CLINC150 10-domain seq. | **`ClassBalancedReservoir`** | **64 KB cap** | **150 / 150** | **54.5%** | — | **65,531 B** |
| Banking77 sequential stream | `Fifo` / `Lru` | 308 of 2,310 | 13 / 77 | 14.2% | — | 44,640 B |
| Banking77 sequential stream | `Reservoir` | 308 of 2,310 | 48 / 77 | 28.3% | — | 44,890 B |
| Banking77 sequential stream | `Diversity` | 308 of 2,310 | 68 / 77 | 36.2% | — | 37,748 B |
| Banking77 sequential stream | **`ClassBalancedReservoir`** | 308 of 2,310 | **77 / 77** | **47.9%** | — | 42,008 B |

---

## 6. Entity Masking Causal Ablation (§19)

Implementation: [`learner.rs`](file:///D:/herd/alr/crates/alr-models/src/learner.rs) (`FeatureMaskMode`) | Audit: [`v5-masking-ablation.json`](file:///D:/herd/alr/data/audit/v5/v5-masking-ablation.json)

| Masking Mode | Banking77 Proto | Banking77 SparseLin | CLINC150 Proto | CLINC150 SparseLin | Paired Swap Acc | Financial Probe Acc | Security Raw Token Isolation |
|---|---:|---:|---:|---:|---:|---:|---|
| `NoneRaw` (pre-masking baseline) | **84.8%** | 88.9% | 85.3% | 91.1% | 100% | 100% | Preserved (`tokenize`) |
| `FullMask` (`mask_entities` V4 default) | 82.1% (`-2.7%`) | 88.2% | 85.3% | 91.1% | 100% | 100% | `mask_entities` collapses actors; raw `tokenize` preserves |
| `SelectiveMask` (preserve initial words + short nums) | **83.9%** (`+1.8%`) | 88.2% | 85.3% | 91.1% | 100% | 100% | Preserved |
| `DualChannel` (`mask_entities` + `raw:`) | 83.7% | **89.2%** | 85.3% | **91.4%** | 100% | 100% | Preserved |

**Diagnosis**: Blindly applying `is_proper_noun` inside `FullMask` masks sentence-initial capitalized Banking77 verbs/nouns (`Refund`, `Card`, `Cancel`), reducing prototype accuracy by `2.7` points on capitalized text while having zero effect on already-lowercased `CLINC150`. Combining channels (`DualChannel`) achieves the strongest linear accuracy on both corpora (`89.2%` / `91.4%`), and security/authorization paths strictly use raw `tokenize(text)`.
