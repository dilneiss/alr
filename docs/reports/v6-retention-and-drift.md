# ALR V6 — Byte-Bounded Retention Under Total Memory Budgets & Drift Self-Correction

**Report scope:** P2 strict total-memory retention (`64 KB .. 16 MB`, forward & reverse task orderings) and longitudinal drift detection with automatic shadow rollback/promotion  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86` · **Rust:** `1.98.1` (`x86_64` Windows, 20 logical CPUs)  
**Runners & Artifacts:**
- [drift.rs](../../crates/alr-models/src/drift.rs) · [v6_retention_and_drift.rs](../../crates/alr-cli/examples/v6_retention_and_drift.rs)
- [v6-retention-budgets.json](../../data/audit/v6/v6-retention-budgets.json) · [v6-drift-self-correction.json](../../data/audit/v6/v6-drift-self-correction.json)

---

## 1. Byte-Bounded Continual Retention Under Strict Total Memory Accounting

Unlike loose episode-count buffers, V6 enforces strict accounting over **store + serialized model weights + metadata indices (`total_bytes_used = store_bytes + model_bytes + meta_bytes <= budget_bytes`)** across five budgets (`64 KB`, `256 KB`, `1 MB`, `4 MB`, `16 MB`) and **both forward and reverse domain arrival orderings** on 150-intent CLINC150 (`70` total runs; **all `70/70` strictly satisfied `within_budget = true`**).

### 1.1 Forward Domain Ordering Results

| Budget (`bytes`) | Policy | Total Bytes (Store / Model / Meta) | Within | Final Acc | Worst Class | Avg Forget | BWT |
|---:|---|---:|---|---:|---:|---:|---:|
| **64 KB** (`65,536`) | `1_fifo` / `2_lru` | `61,758` (`29.5k / 13.6k / 18.6k`) | Yes | 2.0% | 0% | 9.6% | -9.6% |
| | `3_reservoir` | `65,483` (`29.4k / 24.1k / 12.0k`) | Yes | 4.7% | 0% | 28.7% | -28.7% |
| | `5_class_balanced_reservoir` | `53,145` (`29.4k / 12.9k / 10.9k`) | Yes | 17.6% | 0% | 9.2% | -9.2% |
| | `6_importance_hard_replay` | `53,155` (`29.4k / 12.7k / 11.0k`) | Yes | 19.5% | 0% | **6.4%** | **-6.4%** |
| | **`7_prototype_plus_prev_kd`** | `51,122` (`26.1k / 13.0k / 12.0k`) | Yes | **20.1%** | 0% | 7.3% | -7.3% |
| **256 KB** (`262,144`) | `1_fifo` / `2_lru` | `223,209` (`117.9k / 63.5k / 41.9k`) | Yes | 7.5% | 0% | 33.4% | -33.4% |
| | `4_diversity` | `182,498` (`117.9k / 21.2k / 43.4k`) | Yes | 29.6% | 0% | 22.2% | -22.2% |
| | **`5_class_balanced_reservoir`** | `187,483` (`117.9k / 25.0k / 44.6k`) | Yes | **35.9%** | 0% | 14.6% | -14.6% |
| | `6_importance_hard_replay` | `186,887` (`118.0k / 24.4k / 44.6k`) | Yes | 31.0% | 0% | 13.5% | -13.5% |
| | `7_prototype_plus_prev_kd` | `179,582` (`104.8k / 26.4k / 48.4k`) | Yes | 34.3% | 0% | **11.7%** | **-9.8%** |
| **1 MB** (`1,048,576`) | `1_fifo` / `2_lru` | `850,528` (`471.8k / 307.1k / 71.6k`) | Yes | 25.2% | 0% | 80.2% | -80.2% |
| | **`3_reservoir`** | `613,297` (`471.9k / 39.5k / 102.0k`) | Yes | **45.9%** | 0% | 30.2% | -30.2% |
| | `5_class_balanced_reservoir` | `610,614` (`471.8k / 35.3k / 103.5k`) | Yes | 38.3% | 0% | 32.9% | -32.9% |
| | `6_importance_hard_replay` | `610,736` (`471.8k / 35.3k / 103.6k`) | Yes | 36.9% | 0% | 33.4% | -33.4% |
| | `7_prototype_plus_prev_kd` | `558,275` (`419.4k / 35.7k / 103.2k`) | Yes | 37.6% | 0% | **23.9%** | **-20.6%** |
| **4 MB** (`4,194,304`) | `1..5` (FIFO/LRU/Res/Div/CB) | `3,203,530` (`1.74M / 1.37M / 101k`) | Yes | 82.9% | 30% | 9.1% | -8.9% |
| | **`6_importance_hard_replay`** | `4,147,776` (`1.50M / 2.47M / 184k`) | Yes | **86.5%** | **50%** | 5.2% | -5.0% |
| | `7_prototype_plus_prev_kd` | `4,135,260` (`1.50M / 2.45M / 185k`) | Yes | 78.9% | 10% | **3.7%** | **+3.7%** |
| **16 MB** (`16,777,216`) | `1..5` | `15,129,525` (`1.74M / 12.44M / 959k`) | Yes | **90.9%** | **40%** | 0.9% | -0.6% |
| | `6_importance_hard_replay` | `14,889,525` (`1.50M / 12.44M / 959k`) | Yes | **90.9%** | **40%** | 0.9% | -0.6% |
| | `7_prototype_plus_prev_kd` | `14,846,217` (`1.50M / 12.39M / 959k`) | Yes | 87.6% | **40%** | **0.5%** | **+9.3%** |

### 1.2 Reverse Domain Ordering Results

| Budget (`bytes`) | Best Accuracy Policy | Best Acc | `1_fifo` Acc | Lowest Forgetting Policy (Value) | Worst-Class Best |
|---:|---|---:|---:|---|---:|
| **64 KB** | `7_prototype_plus_prev_kd` | **20.7%** | 1.9% | `6_importance_hard_replay` (**13.2%**) | 0% |
| **256 KB** | `5_class_balanced_reservoir` | **36.5%** | 6.7% | `7_prototype_plus_prev_kd` (**17.8%**, BWT `-14.3%`) | 0% |
| **1 MB** | `3_reservoir` | **49.6%** | 23.1% (`83.9%` fgt) | `7_prototype_plus_prev_kd` (**26.8%**, BWT `-24.6%`) | 0% |
| **4 MB** | **`6_importance_hard_replay`** | **87.4%** | 83.5% | `6_importance_hard_replay` (**4.4%**) | **40%** (vs 30%) |
| **16 MB** | `1..6` | **90.5%** | 90.5% | `7_prototype_plus_prev_kd` (**0.2%**, BWT **`+10.1%`**) | **40%** |

**Interpretation:** Below 1 MB, storing raw 150-class sparse weights + metadata starves parameter capacity regardless of eviction strategy (worst-class remains `0%`). Once parameter budget crosses **`4 MB`**, `6_importance_hard_replay` makes full use of slack saved by pruning buffers, improving accuracy from `82.9% -> 86.5%` (forward) and `83.5% -> 87.4%` (reverse), cutting forgetting nearly in half (`9.1% -> 5.2%`), and raising worst-class accuracy from `30% -> 50%`. At `16 MB`, selective policies converge with the unpruned upper bound (`90.5%–90.9%`).

---

## 2. Drift Detection, Adaptation & Automated Shadow Rollback

`DriftDetector` ([drift.rs](../../crates/alr-models/src/drift.rs)) monitors rolling OOD/uncertainty shift, Page-Hinkley confidence drift, and feedback error spikes over a `DriftBaseline` (with Laplace `0.05` smoothing floor and `0.08` binary slack), triggering a shadow candidate after a **150-item post-critical adaptation window** and enforcing strict safety/OOD promotion gates before swapping.

| # | Scenario | Stream Len | False Alarms Pre-Shift | Delay (Steps) | Recovery Time | Action Taken & Reason | Pre-Shift Acc | Post-Recovery Holdout (Cov / Sel) | Deprecated Classes |
|---|---|---:|---:|---:|---:|---|---:|---:|---:|
| 1 | `1_no_drift_stable` | 240 | **0** | — | — | `no_retrain_needed` | 100.0% | **94.0%** (`98.0% / 95.9%`) | 0 |
| 2 | `2_sudden_shift` (shift@70) | 310 | **0** | **2** (`crit@73`) | 153 | **Promoted** (`0.800` vs `0.000`) | 100.0% | **80.0%** (`97.3% / 82.2%`, stream `87.2%`) | 15 |
| 3 | `3_gradual_shift` (shift@60) | 320 | **0** | **4** (`crit@68`) | 158 | **Promoted** (`0.720` vs `0.000`) | 100.0% | **72.0%** (`95.3% / 75.5%`, stream `92.1%`) | 0 |
| 4 | `4_recurring_shift` (shift@60) | 360 | **0** | **2** (`crit@63`) | 153 | **Rolled back** (`cand 0.000 < active 0.940`) | 100.0% | **90.0%** kept (`92.7% / 97.1%`, gate `0.60`) | 15 |
| 5 | `5_new_classes_only` (shift@60) | 300 | **0** | **3** (`crit@66`) | 156 | **Promoted** (`0.817` vs `0.470`) | 100.0% | **81.7%** (`95.0% / 86.0%`, stream `88.0%`) | 0 |
| 6 | `6_changed_label_meaning` (shift@60) | 300 | **0** | **15** (`crit@76`) | 166 | **Promoted** (`0.740` vs `0.693`) | 100.0% | **74.0%** (`97.3% / 76.0%`, stream `74.0%`) | 15 |
| 7 | `7_obsolete_classes_retired` (shift@80) | 260 | **0** | — | 179 | **Promoted** (`0.940` vs `0.940`) | 100.0% | **94.0%** (`98.7% / 95.3%`) | 15 |
| 8 | `8_unsafe_shadow_rollback` (shift@70) | 310 | **0** | **2** (`crit@73`) | 153 | **Rolled back** (`far=0.400 > max 0.150`) | 100.0% | `0.0%` shift, active safe (`cov 56.0%`, gate `0.60`) | 15 |

### Summary of Drift Properties Verified

- **Zero pre-shift false alarms (`0/8` scenarios)** across clean operation, sudden covariate/concept shifts, gradual mixing, recurring return, label semantic flip, class retirement, and poisoned shadow injection.
- **Trough safety during transition:** Before retraining completes in sudden/gradual/new-class shifts, confidence/OOD abstention shields `42.2%–56.4%` of out-of-distribution drift inputs rather than emitting wrong high-confidence predictions.
- **Self-protection on bad candidates:** When a recurring shift makes the latest buffer stale for Banking (`0.000` vs active `0.940`, scenario 4) or an unsafe shadow candidate violates OOD FAR (`0.400 > 0.150`, scenario 8), governance **automatically rolls back**, keeping production integrity intact.
