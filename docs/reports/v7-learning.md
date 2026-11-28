# ALR V7 Continual Learning V2, 5-Seed Selective Distillation, Drift & Shadow Governance Report

**Status:** Validated (`data/audit/v7/v7-learning.json`, `v7_p2_learning_and_compression`)
**Strict Split & Oracle Separation:** All streams operate exclusively on `dev_export` (`train` arrivals, `validation` evaluation, `final_test` untouched). Simulated gold-label queries vs live local `E5OnnxEncoder` (`models/semantic/e5-small`) teacher oracle runs are explicitly separated and reported independently.

## 1. CLINC150 5-Batch Continual Learning V2 (`30 -> 150` Intents)

### V7 Continual Learning V2 Architecture (`crates/alr-models/src/classifiers.rs`)
Previous V6 continual learning (`7b_knowledge_compiler_kd_sharpened`) scored `79.20%` cumulative accuracy (`11.2pp` below `FullRetraining`), suffered `10.00%` Batch-0 forgetting, and still requested `14,861 / 15,000` (`99.1%`) oracle labels.
V7 Continual Learning V2 resolves all three weaknesses via `SparseLinearClassifier::fit_continual_ewc`:
1. **Warm-started parameter transfer + alphabetical `old_class_indices` alignment:** Maps shared token/class weights and biases cleanly across expanding sorted `BTreeSet` label spaces (fixing lexical index drift).
2. **Exact empirical diagonal Fisher EWC regularization:** Computes per-parameter Fisher importance (`x_val^2 * p * (1 - p)`) on retained old-class examples so critical parameters for Batch-0 intents do not drift.
3. **LwF self-distillation + inverse-frequency balanced class weighting:** Equalizes gradient contribution across constrained replay classes vs newly arriving batches.
4. **Intra-batch streaming active oracle (`e5` normalized centroid prototypes + sparse student agreement):** Bypasses external oracle calls once emerging intents stabilize (`>= 4` exemplars) and student/prototype confidence thresholds hold.

### 5-Seed Continual Learning V2 Summary (`seeds = [11, 23, 37, 41, 59]`)

| Metric | V7 Target | V6 Reference (`seed=11`) | V7 CL-V2 5-Seed Mean ± Std | Pass |
|---|---:|---:|---:|---|
| Full retraining upper bound (`seed=11`) | — | 90.40% | 90.93% (`0.9093`) | — |
| Final cumulative accuracy (`150` classes) | `>= 85%` | 79.20% | **88.55% ± 0.89%** (`87.07%–89.87%`) | **Met** |
| Gap vs full retraining | `<= 5.0pp` | 11.20pp | **2.39pp ± 0.89pp** (`1.07pp–3.87pp`) | **Met** |
| Batch-0 forgetting | `<= 5.0%` | 10.00% | **1.93% ± 0.93%** (`0.33%–3.00%`) | **Met** |
| Oracle query reduction | `>= 30%` | 0.93% (`14,861/15,000`) | **48.11% ± 0.07%** (`~7,783 / 15,000` queries) | **Met** |

### Real Local `E5OnnxEncoder` Teacher Oracle Mode (CPU ONNX, Zero Post-Bootstrap Ground Truth)
Using a 10-shot/class bootstrap followed by **live `models/semantic/e5-small` ONNX CPU** predictions over 300 unseen arrivals (`data/audit/v7/v7-learning.json`):
- Live ONNX teacher calls: `300` (`elapsed = 2,997.5 ms`)
- Accepted teacher pseudo-labels: `293 / 300`
- Post-hoc label agreement vs ground truth: **96.25%**
- Resulting distilled 150-class sparse student validation accuracy: **75.67%** (zero gold labels accessed after bootstrap)

### Seed-11 Final Batch Comparison (`batch = 4`, `150` Intents)

| Strategy | Final Accuracy | Batch-0 Forgetting | Notes |
|---|---:|---:|---|
| `1_static_classifier` | 18.80% | 0.00% | Frozen at Batch 0 |
| `2_full_retraining_upper_bound` | 90.93% | 0.00% | `15,000` oracle labels |
| `3_incremental_current_only` | 18.27% | 94.00% | Catastrophic forgetting |
| `4_prototype_learner` | 73.47% | 8.67% | Unbounded similarity drift |
| `5_replay_buffer_512kib` | 80.87% | 7.00% | `2,400`-item cap, no EWC |
| `V7_CL_V2` (`seed=11`, `2 MiB` cap) | **88.67%** | **2.00%** | `7,774 / 15,000` oracle (`48.2%` reduction) |

## 2. 5-Seed Low-Shot Selective Knowledge Distillation (`seeds = [11, 23, 37, 41, 59]`)

| Dataset & Shots | Supervised Sparse Mean ± Std | Unfiltered KD Mean ± Std (Gain / Neg Runs) | Best Selective KD Mean ± Std (Gain / Precision / Neg Runs) |
|---|---:|---:|---:|
| Banking77 `5-shot` | 57.95% ± 1.40% | 55.76% ± 1.21% (`-2.19pp`, **5/5** neg) | **60.18% ± 1.78%** (`7_hard_neg`, **+2.23pp**, `88.7%` prec, **0/5** neg) |
| Banking77 `10-shot` | 69.44% ± 1.19% | 64.10% ± 0.54% (`-5.34pp`, **5/5** neg) | **74.57% ± 1.38%** (`7_hard_neg`, **+5.13pp**, `86.9%` prec, **0/5** neg) |
| Banking77 `20-shot` | 77.58% ± 0.33% | 68.72% ± 1.28% (`-8.87pp`, **5/5** neg) | **81.58% ± 0.76%** (`4_conf_gated`, **+3.99pp**, `95.0%` prec, **0/5** neg) |
| CLINC150 `5-shot` | 68.97% ± 1.91% | 63.56% ± 1.11% (`-5.41pp`, **5/5** neg) | **74.99% ± 1.08%** (`7_hard_neg`, **+6.01pp**, `96.6%` prec, **0/5** neg) |
| CLINC150 `10-shot` | 77.47% ± 0.98% | 67.85% ± 1.13% (`-9.61pp`, **5/5** neg) | **81.63% ± 0.33%** (`5_cls_adapt`, **+4.16pp**, `96.5%` prec, **0/5** neg) |

Unfiltered KD produces negative transfer in **25 / 25** runs across both datasets; V7 selective KD produces **0 / 25** negative-transfer runs across its top strategies while delivering `+2.23pp` to `+6.01pp` gains.

## 3. Non-Blocking Governed Shadow Lifecycle & Abrupt Drift Recovery

- **Governed Shadow Promotion (`ConcurrentSkillRegistry`):**
  - `teacher_self_approval_blocked = true` (proposer actor cannot self-approve).
  - Under **4 concurrent reader threads (`98,536` reads)** during live v2 shadow compilation and atomic snapshot swap: reader latency **`p50 = 14 µs`, `p99 = 28 µs`, `max = 535 µs`** (zero reader locks blocked).
- **Drift Self-Correction (`DriftDetector` + `evaluate_drift_recovery`):**
  - Clean warmup/baseline (`steps 1..35`): **`0` false alarms**.
  - Abrupt post-shift deterioration (`step 36+`): `Warning` detected at `step 39`, `Critical` detected at `step 42`.
  - Unsafe candidate recovery (`25% FAR`): **rolled back automatically**, tightening confidence gate (`0.55 -> 0.70`).
  - Safe candidate recovery (`1.5% FAR`): **promoted cleanly**.
