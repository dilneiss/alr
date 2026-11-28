# ALR V7 Open-World Recognition & OOD Rejection Report

**Status:** Validated (`data/audit/v7/v7-open-world.json`, `v7_p1_intelligence`)
**Strict Split Hygiene:** All classifiers, centroids, 48-cluster background heads, logistic combiners, and Cascade V2 thresholds (`tau_lo`, `tau_hi`, `cascade_min_prob`) were fitted strictly on `train` and `calibration` partitions. Neither `validation` nor `final_test` / `sealed_final` leaked into threshold or combiner estimation.

## 1. Architectural Strategy

Open-world rejection (`crates/alr-models/src/open_world.rs`) combines:
1. **Sub-clustered linear background (`__background__` k=48)** plus per-intent hard-negative OvR detectors (`PerIntentOvrBank`) so diverse unseen banking intents do not average into a single weak background hyperplane.
2. **Linguistic structural guards (`inspect_structural_guard` + `IntentRepresentation`):** Deterministically blocks prompt-injection markers, revoked skills, internal contradictions, multi-word quoted/hypothetical utterances, imperative command negations (while preserving outcome negation incident reports), and ambiguity hedging.
3. **15-feature Open-World V3 logistic combiner (`score_open_world_combiner`):** Integrates softmax margin, background margin, conformal prediction set size, prototype similarity margin, energy gap, OvR support, and structural dampeners.
4. **Execution Cascade V2 (`banking77_open_world_v3_cascade_e5`):** Resolves high-confidence ID (`sc >= tau_hi = 0.96`) and clear OOD (`sc < tau_lo = 0.10` or structural block) purely in Rust sparse Tier 1 (`72.69%` encoder avoidance), escalating only ambiguous/near-topic boundary queries (`443 / 1622`) to the locally verified CPU ONNX encoder (`models/semantic/e5-small`) combined with 70 sibling class centroids and `cal`-fitted cascade verifier.

## 2. Banking77 7-Skill Open-World V3 Results (`136` ID, `407` Near-Topic, `1,436` Siblings, `50` CLINC OOS, `20` Negated, `14` Ambiguous)

| Metric | Target | Pure Sparse V3 (`0` ONNX) | Cascade V2 Sparse + Live `e5-small` ONNX | Status |
|---|---:|---:|---:|---|
| ID Selective Accuracy | high | 99.12% (`112/113`) | **100.00%** (`116/116`) | **Met** |
| ID Coverage | `>= 85%` | 83.09% (`113/136`) | **85.29%** (`116/136`) | **Met** |
| Near-Topic Sibling FAR (`n=407`) | `<= 3%` | 6.14% (`25/407`) | **2.46%** (`10/407`) | **Met** |
| All Sibling OOD FAR (`n=1,436`) | `<= 5%` | **3.20%** (`46/1436`) | **1.95%** (`28/1436`) | **Met** |
| Unrelated CLINC OOS FAR (`n=50`) | `<= 2%` | 4.00% (`2/50`) | **0.00%** (`0/50`) | **Met** |
| Negated Command FAR (`n=20`) | `<= 5%` | **0.00%** (`0/20`) | **0.00%** (`0/20`) | **Met** |
| Ambiguous Hedging FAR (`n=14`) | `<= 5%` | **0.00%** (`0/14`) | **0.00%** (`0/14`) | **Met** |
| AUROC (ID vs OOD) | high | **0.9811** | **0.9751** | Verified |
| AUPR (OOD as positive) | high | 0.9982 | **0.9983** | Verified |
| AURC | low | 0.0019 | **0.0000** | Verified |
| Encoder Avoidance | high | **100.0%** (`0` ONNX) | **72.69%** (`443 / 1622` ONNX calls) | Verified |
| Latency (`p50` / `mean`) | low | sub-millisecond | `989 µs` (`p50`), `3.04 ms` (`mean`), `10.65 ms` (`p95`) | Verified |

### Key Trade-Off Observation (Honest Engineering Analysis)
- Pure bag-of-words sparse V3 already clears the overall sibling target (`3.20% <= 5%`), `NegFAR = 0.00%`, and `AmbigFAR = 0.00%` with zero ONNX dependencies, but lexical n-grams saturate near `6.14%` on near-topic siblings (`pending_card_payment` vs `pending_transfer`) and `4.00%` on unrelated OOS.
- Activating Execution Cascade V2 on the borderline sparse band `[0.10, 0.96)` avoids ONNX on **72.69%** of traffic while cutting near-topic FAR to **2.46%**, total sibling FAR to **1.95%**, unrelated OOS FAR to **0.00%**, and reaching **100.00%** selective ID accuracy at **85.29%** coverage.

## 3. CLINC150 Open-World V3 Results (Full 150 ID + Natural OOS, Pure Sparse `0` ONNX)

Measured from `data/audit/v7/v7-open-world.json`:

| Metric | Target | Pure Sparse CLINC150 OW-V3 |
|---|---:|---:|
| ID Selective Accuracy (`n=1,500`) | high | **94.74%** (`1,244 / 1,313`) |
| ID Coverage | `>= 85%` | **87.53%** (`1,313 / 1,500`) |
| Natural OOS FAR (`n=50`) | `<= 5%` | **2.00%** (`1 / 50`) |
| Macro-F1 (on accepted ID) | high | **0.9465** |
| AUROC / AUPR | high | **0.9819** / **0.6602** |
| AURC | low | **0.0187** |

Pure sparse Open-World V3 passes all CLINC150 targets without requiring ONNX fallback.
