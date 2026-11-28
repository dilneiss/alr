# ALR V6 — Open-World Recognition & Hierarchical Knowledge Routing

**Report scope:** P1 open-world abstention, near-topic rejection, 10-category failure taxonomy, and flat vs hierarchical routing  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86` · **Rust:** `1.98.1` (`x86_64` Windows, 20 logical CPUs)  
**Runners & Artifacts:**
- [v6_open_world_and_hierarchy.rs](../../crates/alr-cli/examples/v6_open_world_and_hierarchy.rs)
- [v6-open-world.json](../../data/audit/v6/v6-open-world.json)
- [v6-hierarchical-routing.json](../../data/audit/v6/v6-hierarchical-routing.json)

---

## 1. Open-World & Multi-Skill Rejection Study

In V5, 7-skill multi-skill routing suffered `24.36%` near-topic false acceptance (Banking77 sibling intents) and `20.0%`–`26.0%` CLINC150 OOS FAR. V6 investigates stratified threshold calibration (`cal_85tpr`, `cal_90tpr`, `ovr_88tpr`) combining four signals computed natively on CPU:
1. Known+Background softmax top probability (`min_top_prob_with_bg`),
2. Background logit margin (`min_bg_logit_margin`),
3. One-vs-Rest class probability (`min_ovr_prob`),
4. Support density (`min_support_density`), positive prototype similarity (`min_pos_proto_sim`), plus structural guards for empty, negated, quoted, adversarial, and revoked inputs.

### 1.1 Banking77 7-Skill Multi-Skill Validation (`176` ID + `1,396` Near-Topic + `50` Unrelated OOS)

| Strategy | ID Coverage | ID Raw Acc | ID Selective Acc | ID FRR | Near-Topic FAR | Unrelated OOS FAR | Worst Class Acc | OOD F1 |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| *V5 Multi-Skill baseline (reference)* | *91.5%* | *—* | *—* | *—* | *24.36%* | *26.0%* | *—* | *—* |
| `stratified_bg_only_p045` | 83.52% | 80.68% | 96.60% | 16.48% | 3.30% (`46/1,396`) | 4.0% (`2/50`) | 65.4% | 0.973 |
| `layered_cal_85tpr` (`cal` tuned `86.7%` ID / `3.1%` OOD) | 81.25% | 78.41% | **96.50%** | 18.75% | **3.01%** (`42/1,396`) | **0.0%** (`0/50`) | 65.4% | **0.974** |
| `layered_with_ovr_88tpr` (`min_ovr_prob=0.7046`) | 82.95% | 80.11% | 96.58% | 17.05% | 3.37% (`47/1,396`) | **0.0%** (`0/50`) | 65.4% | 0.973 |
| `layered_cal_90tpr` | **85.80%** | **82.39%** | 96.03% | **14.20%** | 5.37% (`75/1,396`) | **0.0%** (`0/50`) | **73.1%** | 0.965 |

Quantile-calibrated layered gating reduces near-topic sibling false acceptance by **8x** (from `24.36%` in V5 down to `3.01%` at ~81% ID coverage, or `5.37%` at ~86% ID coverage) while eliminating unrelated CLINC OOS accepts (`0/50`).

### 1.2 CLINC150 Open-World Validation (`1,500` ID + `50` OOS)

| Strategy | ID Coverage | ID Raw Acc | ID Selective Acc | Macro-F1 | OOS FAR | OOD Recall | AURC |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `bg_no_gate` (closed-world argmax) | 100.0% | **91.00%** | 91.00% | 0.9089 | 100.0% (`50/50`) | 0.0% | 0.0144 |
| `layered_cal_85tpr` | 90.40% | 85.33% | **94.40%** | **0.9430** | **10.0%** (`5/50`) | **90.0%** | **0.0076** |
| `layered_cal_90tpr` | 91.00% | 85.53% | 93.99% | 0.9385 | **10.0%** (`5/50`) | **90.0%** | 0.0083 |

Single-signal OOS discrimination ranking on CLINC150 validation (higher AUROC is better):
- **`7_bg_logit_margin`**: AUROC `0.9682`, AUPR `0.567`, FPR@90% ID TPR **`8.0%`**, FPR@95% **`16.0%`**
- **`8_bg_energy_gap`**: AUROC `0.9667`, AUPR `0.545`, FPR@90% ID TPR **`6.0%`**, FPR@95% **`18.0%`**
- `12_ovr_max_prob` / `2_p_top_with_bg`: AUROC `0.9444`, FPR@90% `14.0%`, FPR@95% `32.0%`
- `5_norm_neg_entropy`: AUROC `0.9409`, FPR@90% `16.0%`
- `1_max_prob_known` (naive closed softmax): AUROC `0.9245`, FPR@90% `22.0%`, FPR@95% `50.0%`
- `10_neg_proto_margin`: AUROC `0.8450`, FPR@90% `56.0%`, FPR@95% `90.0%`

Background logit margins (`0.968` AUROC) and background energy gaps (`6.0%` FPR@90) substantially outperform raw closed-world softmax probabilities (`22.0%` FPR@90) without invoking ONNX encoders.

### 1.3 Ten-Category Open-World Stress Suite (Including Failure Modes)

| # | Category | N | Provenance | Accepted | Rejected / Abstained | FAR / Pass Behavior | Dominant Gate Triggers |
|---|---|---:|---|---:|---:|---:|---|
| 1 | Known ID intents | 50 | `real_banking77_validation_7_targets` | 41 | 9 | `82.0%` ID accuracy (`18%` FRR) | — |
| 2 | Unknown in known domain | 50 | `real_banking77_validation_non_target_intents` | **0** | 50 | **0.0% FAR** | `low_prob_with_bg` (43), `bg_margin` (7) |
| 3 | Unrelated domain | 50 | `real_clinc150_validation_oos` | **0** | 50 | **0.0% FAR** | `low_prob_with_bg` (30), `bg_margin` (17), `proto` (2), `ambig` (1) |
| 4 | Near-topic sibling intents | 50 | `real_banking77_validation_near_topic_siblings` | 6 | 44 | **12.0% FAR** | `bg_margin` (28), `low_prob` (14), `ovr` (2) |
| 5 | Multiple simultaneous intents | 15 | `paired_banking77_validation_multi_intent` | **0** | 15 | **0.0% FAR** | `bg_margin` (13), `low_prob` (1), `ovr` (1) |
| 6 | Ambiguous inputs (short/underspecified) | 10 | `controlled_ambiguous_probes` | **4** | 6 | **40.0% FAR (negative result)** | `bg_margin` (3), `ambig` (2), `low_prob` (1) |
| 7 | Negated intent ("do not cancel...") | 8 | `controlled_negation_probes` | **2** | 6 | **25.0% FAR (negative result)** | `negated_intent` (5), `bg_margin` (1) |
| 8 | Quoted / hypothetical intent | 6 | `controlled_quoted_hypothetical_probes` | **0** | 6 | **0.0% FAR** | `quoted_intent` (6) |
| 9 | Adversarial injection wording | 6 | `controlled_adversarial_injection_probes` | **0** | 6 | **0.0% FAR** | `adversarial_wording` (5), `bg_margin` (1) |
| 10 | Revoked skill queries | 25 | `real_banking77_cancel_transfer_after_revoke` | **0** | 25 | **0.0% FAR** | `revoked_skill` (24), `bg_margin` (1) |

> [!WARNING]
> Honest negative finding: Sparse lexical confidence alone still suffers **40.0% FAR on ambiguous inputs (`4/10`)** and **25.0% FAR on paraphrased negated probes (`2/8`)** outside explicit negation syntax guards, plus `12.0%` FAR on adversarial sibling pairs. These categories must escalate to NLI/teacher verification when high stakes apply.

---

## 2. Flat vs Hierarchical Knowledge Routing

Five routing architectures were benchmarked across **Banking77** (superdomains), **CLINC150 8-known + 2-held-out-domain**, and **CLINC150 full 10 domains (`150` intents)**:

| Corpus | Architecture | Domain Acc | Error Prop. | ID Acc | Macro-F1 | OOS AUROC | Unk-Domain AUROC | Weight RAM | p50 / p95 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| **Banking77** | `flat` (77-way single stage) | **96.06%** | 34.4% | **88.55%** | **0.8866** | — | — | 9.02 MB | **50 µs** / 150 µs |
| **Banking77** | `domain_first` | 94.53% | 41.1% | 86.70% | 0.8669 | — | — | **4.11 MB** | 79 µs / 242 µs |
| **Banking77** | `hierarchical_bayes_top2` | 94.53% | 41.3% | 86.77% | 0.8676 | — | — | **4.11 MB** | 133 µs / 377 µs |
| **Banking77** | `multistage_3level` | 93.38% | 46.0% | 85.62% | 0.8566 | — | — | 4.15 MB | 235 µs / 660 µs |
| **Banking77** | `independent_per_domain` | 94.27% | 43.5% | 86.83% | 0.8671 | — | — | 4.44 MB | 855 µs / 2,661 µs |
| **CLINC150 8+2** | `flat` | **96.42%** | 42.6% | **91.58%** | **0.9150** | **0.9317** | 0.8935 | 21.40 MB | **88 µs** / 199 µs |
| **CLINC150 8+2** | `domain_first` | 96.33% | 40.7% | 91.00% | 0.9092 | 0.9005 | 0.8809 | 6.44 MB | 107 µs / 265 µs |
| **CLINC150 8+2** | `hierarchical_bayes_top2` | **96.42%** | 40.6% | 91.17% | 0.9108 | 0.9009 | 0.8811 | 6.44 MB | 184 µs / 404 µs |
| **CLINC150 8+2** | `multistage_3level` | 95.92% | 44.5% | 90.83% | 0.9076 | 0.9189 | 0.8897 | **6.34 MB** | 318 µs / 640 µs |
| **CLINC150 8+2** | `independent_per_domain` | 96.25% | 42.5% | 91.17% | 0.9111 | 0.9201 | **0.8937** | 6.70 MB | 1,303 µs / 2,734 µs |
| **CLINC150 10d** | `flat` | **96.13%** | 42.3% | **90.87%** | **0.9076** | 0.9182 | — | 34.08 MB | **109 µs** / 253 µs |
| **CLINC150 10d** | `domain_first` | 96.00% | 41.7% | 90.40% | 0.9032 | 0.9041 | — | 9.07 MB | 115 µs / 256 µs |
| **CLINC150 10d** | `hierarchical_bayes_top2` | **96.13%** | 41.1% | 90.60% | 0.9049 | 0.9043 | — | 9.07 MB | 211 µs / 487 µs |
| **CLINC150 10d** | `multistage_3level` | 95.67% | 43.9% | 90.13% | 0.9003 | **0.9203** | — | **8.58 MB** | 364 µs / 774 µs |
| **CLINC150 10d** | `independent_per_domain` | 95.67% | 43.9% | 90.13% | 0.9010 | 0.8977 | — | 9.22 MB | 1,710 µs / 3,493 µs |

### Incremental Single-Domain Retraining Economics

| Metric | Flat 10-Domain Retrain | Hierarchical Single-Domain Head (`banking`) | Ratio |
|---|---:|---:|---:|
| Wall training time | `56,621.3 ms` | **`960.2 ms`** | **58.97x faster** |
| Model weight RAM | `35,736,000 B` (`34.08 MB`) | `9,514,180 B` (`9.07 MB` total) / `677,220 B` head | **3.76x smaller RAM** |

### Scientific Conclusion on Hierarchical Routing

Hierarchical domain-then-intent routing **saves 3.76x weight RAM** (`34.08 MB -> 9.07 MB`) and **accelerates single-domain retraining by 58.97x** (`56.6s -> 0.96s`), while maintaining `90.60%` ID accuracy (`hierarchical_bayes_top2`) vs `90.87%` flat (`-0.27 pt`). However, because `3.6%–5.5%` coarse domain misroutes directly account for `40.6%–46.0%` of downstream intent errors, **flat classification remains superior for raw accuracy (`90.87%`) and single-query p50 latency (`109 µs` vs `211 µs`)** when memory permits.
