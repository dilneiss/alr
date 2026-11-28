# ALR V7 — Phase 0 Complete Architectural Audit & Baseline Truth

> Phase: P0.1 Complete Architecture Audit (ALR V7 Core Excellence)
> Git base: `5c1e5d1cdd3181ea28f4feb5fcae0324e920226c`
> Language policy: English-only (new prose, code, comments, tests, reports)

---

## 1. Workspace Topology (23 Crates, 147 Files, 110,241 Source Lines)

Measured directly across `crates/*/src/**/*.rs` before V7 edits:

| Crate | Source Files | Rust Lines | Role in Runtime | Coupling / Audit Observation |
|---|---:|---:|---|---|
| `alr-core` | 10 | 766 | Core domain traits & data structs (no I/O) | Clean foundation |
| `alr-execution` | 5 | 1,221 | Input guards, emergency stop, execution safety | Coupled with desktop/game controls |
| `alr-models` | 31 | 20,953 | Canonical sparse/dense ML, calibration, compression, open-world, JEV playground, datasets | Split across `jev_playground.rs` (`4,215` LOC) and `decision_runtime.rs` (`848` LOC) |
| `alr-semantic` | 7 | 1,421 | Optional ONNX E5/NLI runtime, SHA-256 `ModelStore`, `semantic_query_text` | Gated behind `onnx` feature cleanly |
| `alr-memory` | 10 | 2,833 | SQLite WAL, Qdrant semantic store, chunking, retrieval eval | Clean separation |
| `alr-learning` | 5 | 401 | Tabular Q-learning & replay | Legacy RL core |
| `alr-llm` | 4 | 330 | `LlmTeacher` trait, mock & OpenAI-compatible teacher | Optional teacher fallback |
| `alr-connectors` | 13 | 14,208 | External REST/SaaS connectors, webhook HMAC, task queues, circuit breaker | Large connector surface bundled into `alr-cli` by default |
| `alr-agent` | 33 | 16,786 | Agent loops, support agent, security boundaries, `SystemOneEngine` | **`SystemOneEngine` (`958` LOC) duplicates `jev_playground::JevTypedJudgeEngine`** |
| `alr-mcp` | 2 | 295 | MCP JSON-RPC tool server | Routes `alr.decide` through `SystemOneEngine::ask_with_service` |
| `alr-browser` | 7 | 976 | CDP browser driver + test web app | Bundled unconditionally in `alr-cli` |
| `alr-perception` | 8 | 2,288 | Frame processing & screen detectors | Bundled unconditionally in `alr-cli` |
| `alr-snake` | 6 | 703 | Snake discrete simulation & renderer | Bundled unconditionally in `alr-cli` |
| `alr-games` | 7 | 4,614 | Game arenas | Bundled unconditionally in `alr-cli` |
| `alr-spatial` | 2 | 1,087 | Spatial/3D navigation helpers | Bundled unconditionally in `alr-cli` |
| `alr-world` | 3 | 492 | Environment world models | Bundled unconditionally in `alr-cli` |
| `alr-environment` | 3 | 789 | Environment abstractions | Bundled unconditionally in `alr-cli` |
| `alr-sandbox` | 1 | 300 | Sandbox safety harness | Bundled unconditionally in `alr-cli` |
| `alr-transfer` | 1 | 226 | Domain transfer utilities | Small wrapper crate |
| `alr-validation` | 1 | 234 | Validation helpers | Small wrapper crate |
| `alr-improvement` | 1 | 335 | Self-improvement experiments | Dev-dependency of `alr-cli` |
| `alr-multiagent` | 1 | 381 | Multi-agent orchestration | Dev-dependency of `alr-cli` |
| `alr-cli` | 13 | 38,602 | Unified CLI, HTTP playground server (`21,357` LOC), `main.rs` (`11,413` LOC), Learning Lab | **84.9% of crate LOC lives in two monolithic files; pulls all crates even under `--no-default-features`** |
| **Total** | **147** | **110,241** | **23 crates** | High binary & compile coupling in `alr-cli` |

---

## 2. Execution Paths & Fragmentation Map

Today, typed decisions (`Choice`, `Noul`, `Score`) and learned skill execution follow **three diverging paths** instead of one single canonical runtime:

1. **Path A — `/v1/systemone`, MCP `alr.decide`, CLI `alr decide`:**
   * Callers: `playground_server.rs` (`handle_systemone`), `crates/alr-mcp/src/server.rs` (`alr.decide`), `crates/alr-cli/src/main.rs` (`Commands::Decide`), `real_engines.rs`.
   * Engine: `alr_agent::systemone::SystemOneEngine` (`958` LOC) wrapped by `UnifiedDecisionService::ask_with_service`.
   * Defect: Uses older keyword/bag-of-words heuristics (`evaluate_choice`, `evaluate_noul`, `evaluate_score`) separate from deterministic predicate AST evaluation and ordinal PAVA scoring.

2. **Path B — Playground & Benchmark Harnesses (`/v1/jev/decide`, `teacher_adapter`, `kit_eval`, examples):**
   * Callers: Playground JEV endpoints, `teacher_adapter.rs`, `kit_eval.rs`, `kit_jev.rs`, `v4_*`, `v5_*`, `v6_*`.
   * Engine: `alr_models::jev_playground::JevTypedJudgeEngine` (`4,215` LOC) calling `noul_predicates::evaluate_predicate` and ASSIN2/ordinal helpers.
   * Defect: Separate type system (`JevDecisionRequest`/`JevAnswerOutput`) from `SystemOneEngine` (`SystemOneRequest`/`SystemOneAnswer`) and `UnifiedDecisionService` (`DecisionEnvelope`).

3. **Path C — Fast Column-Indexed Multi-Skill Execution (`IndexedSharedSkillBank`):**
   * Location: `crates/alr-models/src/compression.rs` (`858–950`) and `v6_adaptive_runtime_and_perf.rs`.
   * Defect: `IndexedSharedSkillBank` (`36 µs p50`, `21,367 req/s` in V6 benchmarks) is **not wired** into `CompiledSkillStore` or live decision serving, where persisted multi-skill evaluation fell back to `MultiSkillExecutor` (`216–319 µs p50`, linear weight duplication `7.0x`).

---

## 3. Observed Architectural Debt & Safety/Performance Gaps

1. **Duplicate Typed-Decision Engines (`SystemOneEngine` vs `JevTypedJudgeEngine`):**
   Produces transport/surface divergence between `/v1/systemone` / `alr.decide` / `alr decide` and Playground JEV evaluation.
2. **Ad-Hoc Non-Invalidating Cache (`LearningLedger` / `HashMap`):**
   `LearningLedger` hashes query text (`FNV-1a`) in `playground_server.rs` without key dimensions for tenant, model version, active skill bank revision, skill revocations, calibration artifact hash, risk policy, or drift generation.
3. **Monolithic `alr-cli` Feature Coupling & Unconfigured Release Profile:**
   Root `Cargo.toml` has no `[profile.release]` tuning (`lto`, `codegen-units`, `strip`), and `alr-cli --no-default-features` still links `21` internal crates plus GUI/game/connector/browser dependencies -> `24,521,216 B` (`23.39 MiB` / `24.52 MB`) minimal Windows binary.
4. **Incomplete Final Evaluator & Frozen Schema:**
   * `FrozenModelArtifact` (`crates/alr-models/src/frozen_candidate.rs`) only covers 3 V5 variants (`SparseLinear`, `DenseE5Linear`, `NoulBinarySparse`), omitting compressed `ALRCS1` sparse models, `OrdinalScorePredictor`, `IndexedSharedSkillBank`, and `LayeredGateConfig` open-world gates.
   * `FullFinalEvalReport` (`crates/alr-models/src/external_datasets.rs`) lacks `micro_f1`, `frr`, `aupr`, `per_class_metrics`, `risk_coverage_curve`, `failure_taxonomy`, `report_sha256`, and explicit ordinal scoring reports.
5. **Binary Unit Ambiguity & Missing Peak RSS:**
   V6 reports and JSONs frequently divided binary byte counts by `1_048_576` while labeling the field `*_mb`, without consistently distinguishing `bytes`, `MiB` (`1,048,576`), `MB` (`1,000,000`), and live process Peak RSS.
6. **Giant Single Files:**
   `playground_server.rs` (`21,357` LOC), `main.rs` (`11,413` LOC), and `jev_playground.rs` (`4,215` LOC) concentrate HTTP routing, HTML rendering, business logic, and benchmarks in single translation units.
7. **Tooling Availability on Local Windows Host vs CI:**
   Verified available locally: `rustc 1.98.1`, `aarch64-unknown-linux-gnu` target, Docker daemon `29.4.0` (Linux containers), Node `v24.21.0`, Python `3.11.9`, PHP/Composer (Herd). Not installed locally: `cargo-audit`, `cargo-deny`, `cross`, `aarch64-linux-gnu-gcc`.

---

## 4. Verified V6 Quantitative Baselines (From `data/audit/v6/*.json`)

All figures below are reproduced verbatim from committed V6 development/validation artifacts (zero `sealed_final` access):

| Area | V6 Reference Measurement (Artifact) | Target Gap for V7 |
|---|---|---|
| Single sparse classifier latency (`banking77_sparse_f32`) | `50 µs` p50, `149 µs` p95, `241 µs` p99, `15,155 req/s` (`v6-performance-certification.json`) | Reduce hot-path allocations & token overhead |
| Single compressed `i8` latency (`banking77_compressed_i8`) | `48 µs` p50, `130 µs` p95, `196 µs` p99, `16,712 req/s` (`v6-performance-certification.json`) | Push speed while recovering `i8` accuracy loss |
| Multi-skill 7-head (`independent_persisted_7skills` vs `indexed_shared_column_csr`) | Persisted `216 µs` p50 (`3,781 req/s`); Indexed CSR `36 µs` p50 (`109 µs` p95, `21,367 req/s`) (`v6-performance-certification.json`) | Wire indexed CSR live; push 7-skill `<= 25 µs` p50, `>= 30,000 req/s` |
| Compression Banking77 (`keep_75pct_f16` / `keep_50pct_i8` / `keep_35pct_i8`) | `90.52%` @ `7,440,057 B` (`7.10 MiB`); `85.81%` @ `3,814,913 B` (`3.64 MiB`); `72.14%` @ `2,559,340 B` (`v6-knowledge-compression.json`) | Achieve `<= 5 MiB` (`5,242,880 B`) with high accuracy preserved |
| Compression CLINC150 (`keep_50pct_i8` / `keep_25pct_i8`) | `93.13%` @ `13,483,122 B` (`12.86 MiB`); `86.53%` @ `5,988,467 B` (`5.71 MiB`) (`v6-knowledge-compression.json`) | Achieve `<= 8 MiB` (`8,388,608 B`) preserving `>= 93%` |
| Open-World Banking77 7-skill (`layered_cal_85tpr` / `layered_cal_90tpr`) | `85tpr`: `2.90%` FAR, `81.25%` ID cov (`96.50%` sel); `90tpr`: `5.19%` FAR, `85.80%` ID cov (`96.03%` sel) (`v6-open-world.json`) | Keep FAR `<= 3–5%` while raising ID coverage `>= 85%` |
| Open-World 10-category stress (`1_known`, `4_near_topic`, `6_ambiguous`, `7_negated`) | Known `82%` acc (`18%` rej), Near-topic `12%` FAR, Ambiguous `40%` FAR, Negated `25%` FAR (`v6-open-world.json`) | Near-topic `<= 3%`, Ambiguous `<= 5%`, Negation `<= 3%` |
| Open-World CLINC150 (`layered_cal_85tpr`) | `10.0%` FAR, `90.4%` ID cov, `94.4%` sel acc (`v6-open-world.json`) | Reduce CLINC OOS FAR `<= 5%` |
| Continual Learning 5 batches (`7b_knowledge_compiler_kd_sharpened` vs `2_full_retraining`) | Batch 4: `79.20%` acc vs `90.40%` full-retrain (`11.20 pp` gap), `10.00%` B0 forgetting, `46.0%` OOS FAR (`v6-continuous-learning.json`) | Cumulative `>= 85%`, gap `<= 5 pp`, forgetting `<= 5%` |
| Tight memory retention (`64 KiB` / `256 KiB` / `1 MiB` / `4 MiB` / `16 MiB`) | `20.73%` / `36.47%` / `49.60%` / `87.40%` / `90.87%` (`v6-retention-budgets.json`) | Dramatically raise sub-1 MiB retention efficiency |
| ASSIN 2 Ordinal Score (5-level STS) | `MAE = 0.3849`, `RMSE = 0.5549`, `Spearman = 0.8067`, `Exact = 74.2%`, `Within-1 = 96.0%` (`v6-score-ordinal.json`) | Add Kendall tau & freeze into candidate suite |
| Minimal `--no-default-features` Windows Binary | `24,521,216 B` (`23.39 MiB` / `24.52 MB`), 391 SBOM crates (`v6-release-verification.json`) | Reduce minimal binary `<= 20 MiB` (`20,971,520 B`) |

---

## 5. Ranked Initial Architecture Bottlenecks

1. **Decision-Path Split (`SystemOneEngine` vs `JevTypedJudgeEngine`):** Prevents uniform Noul predicate evaluation, intent representation, open-world gating, and caching across REST/MCP/CLI/Playground.
2. **Sparse Allocation & String Hashing on Every Inference:** `SparseLinearClassifier` and `CompressedSparseClassifier` tokenize/lowercase/build temporary maps per call rather than reusing thread-local/stack scratch buffers + single-pass column CSR (`IndexedSharedSkillBank` exists only in benchmarks).
3. **Continual Learning Feature-Weight Drift & OOS Spike (`79.2%` vs `90.4%`):** Incremental compiled batches lack Fisher/importance regularization, prototype alignment, or clean class-balanced distillation, leading to `10%` forgetting and `46%` OOS FAR by batch 4.
4. **Compression Vocabulary Dropoff (`26.3 -> 3.64 MiB` costs `4.9 pp`):** Greedy per-column L2 norm pruning drops rare high-discriminative class indicators; feature hashing/shared-dictionary + product/scalar quantization + calibration-aware pruning are needed to break `<= 5 MiB` / `<= 8 MiB` without accuracy collapse.
5. **Absence of Semantic Structuring (`IntentRepresentation`):** Bag-of-n-grams treats `"I did not lose my card"`, `"I asked if losing a card incurs a fee"`, and `"I lost my card"` nearly identically, causing `25%` negation FAR and `40%` ambiguous FAR in the 10-category test.
