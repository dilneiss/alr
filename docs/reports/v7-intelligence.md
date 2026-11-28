# ALR V7 Intelligence, Typed Decision Primitives & Cascade V2 Report

**Status:** Validated (`data/audit/v7/v7-intelligence.json`, `v7_p1_intelligence`)
**Canonical Engine Consolidation:** `SystemOneEngine` (`crates/alr-agent/src/systemone.rs`) delegates to the single canonical `JevTypedJudgeEngine` (`crates/alr-models/src/jev_playground.rs`), eliminating duplicate heuristic rules across REST, MCP, and embedded SDK paths (`tests/v7_transport_parity_tests.rs`, `2 passed; 0 failed`).

## 1. Typed Decision Primitive Benchmarks (Development `validation` Split)

Measured in `data/audit/v7/v7-intelligence.json` (`train` + `calibration` only used for fitting; `final_test` and `sealed_final` remain untouched):

### `Choice` & `Noul` Classification

| Primitive & Dataset | Accuracy | Macro-F1 / AffPrec | Calibration / Ranking |
|---|---:|---:|---|
| `Choice` — Banking77 (77 intents) | **88.80%** (`0.8880`) | Macro-F1 `0.8881` | ECE `4.72%`, AURC `0.0185` |
| `Choice` — CLINC150 ID (150 intents) | **90.87%** (`0.9087`) | — | — |
| `Noul` — ASSIN 2 Entailment | **90.00%** (`0.9000`) | AffPrec `89.68%`, Macro-F1 `0.9000` | Brier `0.0863` |

### `Score` — Ordinal 5-Level STS (`OrdinalScorePredictor`, ASSIN 2, `N = 500`)

| Metric | Value |
|---|---:|
| MAE (0–4 scale) | **0.3830** |
| RMSE (0–4 scale) | **0.5507** |
| Spearman rank correlation (`rho`) | **0.8092** |
| Kendall tau (`tau`) | **0.6284** |
| Exact level agreement | **74.2%** |
| Within-1 level agreement | **96.0%** |
| Mean bias | `+0.1074` |

## 2. Execution Cascade V2 Budget Profiles

Evaluated in `data/audit/v7/v7-intelligence.json` across Banking77 7-skill validation ID (`136`) and OOD (`200`) slices using `UnifiedDecisionService::plan_cascade` and `ExecutionBudgetController`:

| Profile | Max Budget (`µs`) | Sem / Teach Caps | ID Coverage | ID SelAcc | OOD FAR (`n=200`) | Semantic Escalations | Wall (`µs`) |
|---|---:|---:|---:|---:|---:|---:|---:|
| `minimal` | 250 | 0 / 0 | 75.00% (`102/136`) | 99.02% | **0.00%** | 0 | 17 |
| `fast` | 1,000 | 0 / 0 | 88.24% (`120/136`) | **99.17%** | **0.00%** | 0 | 11 |
| `balanced` | 25,000 | 1 / 0 | 97.79% (`133/136`) | 97.74% | 1.00% (`2/200`) | 1 | 61 |
| `accurate` | 100,000 | 2 / 1 | **98.53%** (`134/136`) | 97.76% | 1.00% (`2/200`) | 2 | 24 |
| `high_assurance` | 250,000 | 4 / 2 | 55.15% (`75/136`) | **100.00%** | **0.00%** | 4 | 63 |
| `adaptive` | 50,000 | 1 / 1 | **92.65%** (`126/136`) | **98.41%** | **0.00%** | 1 | 57 |

## 3. Transport Parity & Cache Invalidation

`tests/v7_transport_parity_tests.rs` verifies identical structured responses across:
- REST `/v1/systemone` & `/api/v1/decisions`
- MCP `alr.decide`
- Rust direct `SystemOneEngine::ask` & `JevTypedJudgeEngine::evaluate`

`VersionedDecisionCache` epoch invalidation verified across `dataset_hash`, `calibration_version`, `feature_schema_version`, `skill_revision`, and `policy_epoch` transitions (`cache_policy::tests::invalidates_on_all_semantic_epoch_transitions`).
