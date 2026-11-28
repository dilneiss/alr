# ALR V5 Final Report — Knowledge Distillation, External Evaluation & Local Adaptive Runtime

**Date**: 2026-11-28  
**Base Commit**: `cb70c43` (branch `main`)  
**Evaluation Boundary**: All metrics reported below are measured on verified development/calibration/validation splits (`dev_export`). Upstream `final_test` partitions remain structurally isolated under `sealed_final_eval::FinalEvalHandle` outside `dev_export` and were never used for training, threshold tuning, or model selection. Legacy `kit-jev-v2` `sealed_final` remains explicitly excluded and recorded as spent.

---

## 1. Executive Summary & Mission Verdict

ALR V5 set out to prove or disprove with independent public benchmarks whether the runtime can **acquire domain-specific knowledge from validated examples, generalize to unseen inputs, and compile expensive teacher inference into cheap, deterministic, Rust-native local decisions**.

**Verdict**: **Confirmed under validated teacher supervision — with explicit failure boundaries.**
1. **Zero-shot semantic similarity was right to be rejected in V4, and supervised boundary learning + distillation succeeds**: While zero-shot `e5-small` label matching scores only `51.02%` on Banking77 (`63.07%` on CLINC150), learning convex decision boundaries from labeled examples achieves **`92.43%`** hybrid accuracy (`91.41%` E5 linear) on Banking77 and **`96.93%`** E5 linear (`96.67%` hybrid) on CLINC150. Distilling a validated E5 teacher into a pure-Rust **`SparseLinearClassifier` student (`0` ONNX calls at serving time)** lifts unseen validation accuracy above the teacher's clean supervised sparse equivalent on both benchmarks (**`90.71%`** vs `88.87%` on Banking77; **`94.67%`** vs `91.13%` on CLINC150) at **`69 µs` median latency (`11,397 req/s`)** — roughly **200x faster** than running `e5-small` ONNX per query (`13.79 ms`, `68.1 req/s`).
2. **Brazilian Portuguese binary entailment generalizes locally without ONNX**: On **ASSIN 2** (`Entailment` vs `None`, preserving original label semantics), ALR's sparse [`NoulBinaryDomainClassifier`](file:///D:/herd/alr/crates/alr-models/src/noul_router.rs) executes in **`189 µs`** with **`0` ONNX calls** and reaches **`87.80%` accuracy (`AUC 0.951`, `84.4%` affirmative precision)**, outperforming zero-shot `minilmv2-l6-mnli` (`80.40%`, `AUC 0.890`, `5.45 ms`) and `e5-small` cosine (`68.40%`, `AUC 0.898`).
3. **Adaptive inference & continual retention solve cost and forgetting**: [`DecisionBudgetProfile::Adaptive`](file:///D:/herd/alr/crates/alr-models/src/decision_runtime.rs) eliminates **`97.0%`** of ONNX encoder calls on Banking77 (`0.73 ms` estimated E2E latency) and **`79.5%`** on CLINC150 while dropping CLINC150 out-of-scope false acceptance from **`100.0% -> 20.0%`**. Under bounded memory streams, [`EvictionPolicy::ClassBalancedReservoir`](file:///D:/herd/alr/crates/alr-models/src/learner.rs) retains **`150/150` CLINC150 classes** and **`77/77` Banking77 classes**, preventing complete Domain-1 catastrophic forgetting (`62.0%` retained vs `0.0%` under FIFO/LRU).
4. **Failure boundaries identified honestly**: Unfiltered 10-shot pseudo-label distillation damaged sparse accuracy (`-7.6 pts` on Banking77, `-6.3 pts` on CLINC150); closed-world 7-skill composition produced `87.03%` near-topic false acceptance before adding explicit `__background__` training (`24.36%`); `Beta` and unguarded `Platt` calibrators misfitted specific probability distributions (`NLL 1.77–5.80`); and `minilmv2-l6-mnli` NLI hypothesis templates stayed weak on Kit-JEV policy rules (`AUC 0.557–0.581`).

---

## 2. V4 Baseline vs V5 Measured Comparison

| Dimension | V4 Baseline | V5 Result | Primary Evidence |
|---|---:|---:|---|
| Workspace tests (`cargo test --workspace`) | 613 passing | **639 passing**, 0 failed, 1 ignored (`116` targets) | [`Cargo.toml`](file:///D:/herd/alr/crates/alr-cli/Cargo.toml), §6 below |
| External benchmarks & isolation | Missing (`sealed_final` spent) | **Banking77, CLINC150, ASSIN 2** imported & SHA-256 verified (`final_eval=isolated`) | [`v5-external-evaluation.md`](file:///D:/herd/alr/docs/reports/v5-external-evaluation.md) |
| Intent generalization (zero-shot -> learned) | `53.0%` lex / `28.2%` E5 (Kit Choice) | **B77 `92.43%` hybrid / `91.41%` E5**, **CLINC `96.93%` E5 / `96.67%` hybrid** | [`v5-baselines-curves.json`](file:///D:/herd/alr/data/audit/v5/v5-baselines-curves.json) |
| Zero-ONNX distilled student (`SparseKD`) | Missing | **B77 `90.71%`** (`+1.84 pts`), **CLINC `94.67%`** (`+3.54 pts`), `0` ONNX calls | [`v5-distillation.json`](file:///D:/herd/alr/data/audit/v5/v5-distillation.json) |
| Binary entailment (`pt-BR` ASSIN 2) | Missing (`47.3%` aff. prec on Noul) | **`87.80%` acc / `84.4%` aff. prec / `AUC 0.951`** (`189 µs`, `0` ONNX) | [`v5-noul-assin2.json`](file:///D:/herd/alr/data/audit/v5/v5-noul-assin2.json) |
| Kit-JEV Noul `Val+Holdout (199)` | `76.2%` cov (`47.3%` aff. prec) | **`TaskRoutedHybrid`: `42.7% -> 60.8%` (`AUC 0.487 -> 0.613`)** | [`v5-noul-assin2.json`](file:///D:/herd/alr/data/audit/v5/v5-noul-assin2.json) |
| Adaptive cascade E5 avoidance + OOS | 100% E5 or lexical split | **`97.0%` (B77) / `79.5%` (CLINC) fewer E5 calls**; OOS FAR `100% -> 20.0%` | [`v5-adaptive-cascade.json`](file:///D:/herd/alr/data/audit/v5/v5-adaptive-cascade.json) |
| Held-out calibration ECE (with 95% CI) | Kit-JEV internal only | **B77 `0.0381 -> 0.0112`**, **CLINC `0.0372 -> 0.0086`**, **ASSIN 2 `0.0854 -> 0.024`** | [`v5-calibration-eval.json`](file:///D:/herd/alr/data/audit/v5/v5-calibration-eval.json) |
| Persistent compiled skills & multi-skill OOD | Missing | Schema V2, SHA-256 verified, revocation, `__background__` FPR `-62.7 pts` | [`v5-multiskill-banking.json`](file:///D:/herd/alr/data/audit/v5/v5-multiskill-banking.json) |
| Continual retention (10 domains / B77 stream) | Reservoir / Diversity only | **`ClassBalancedReservoir` (`150/150` / `77/77` classes, `64 KB` cap)** | [`v5-retention.json`](file:///D:/herd/alr/data/audit/v5/v5-retention.json) |
| CPU student throughput & paired HTTP ON/OFF | `1.21 ms` p50 (`13.80 ms` p95) | **`69 µs` (`11,397 QPS`)** student; **`0.418 ms` p50 ON vs `0.380 ms` OFF** (`c=1`) | [`v5-perf-bench.json`](file:///D:/herd/alr/data/audit/v5/v5-perf-bench.json) |
| Learning Lab MVP & integration clients | Missing | Live REST + UI workflow, `alr decide`, MCP `alr.decide`, 5 language clients | [`learning_lab.rs`](file:///D:/herd/alr/crates/alr-cli/src/learning_lab.rs) |
| Minimal packaging & optional ONNX | Coupled in default build | `--no-default-features` check passes, `0` weights bundled, release workflow | [`.github/workflows/release.yml`](file:///D:/herd/alr/.github/workflows/release.yml) |

---

## 3. Suite Reports Index

Detailed empirical breakdowns, confidence intervals, hyperparameters, and audit links are documented across the four domain reports:

1. **External Benchmarks, Isolation, Supervised Semantics & ASSIN 2**: [`v5-external-evaluation.md`](file:///D:/herd/alr/docs/reports/v5-external-evaluation.md)
   - Dataset manifests (`banking77`, `clinc150`, `assin2`), structural isolation (`DevDatasetBundle` vs `FinalEvalHandle`), 5-seed learning curves (`B0`–`B9`), supervised ablations (`A`–`D`), ASSIN 2 entailment/similarity, and Kit-JEV Noul task routing.
2. **Distillation, Adaptive Cascades, Active Learning, Retention & Masking**: [`v5-learning-and-distillation.md`](file:///D:/herd/alr/docs/reports/v5-learning-and-distillation.md)
   - `SparseKD` full-train transfer vs 10-shot negative distillation, `DecisionBudgetProfile` latency/accuracy/OOS Pareto, 6-strategy active learning (`margin +5.3 pts` over random on Banking77), `ClassBalancedReservoir` byte-capped retention, and `FeatureMaskMode` (`FullMask` `-2.7 pts` vs `DualChannel` `89.2%`/`91.4%`).
3. **Compiled Knowledge Runtime, Calibration Parity, Score Guard & Learning Lab**: [`v5-knowledge-runtime.md`](file:///D:/herd/alr/docs/reports/v5-knowledge-runtime.md)
   - Schema V2 persistent skills, recursive JSON proposal allowlisting, `__background__`-aware 7-skill Banking77 evaluation, REST (`POST /v1/systemone`) = MCP (`alr.decide`) = CLI (`alr decide`) calibration parity, held-out calibration (`Platt`/`Temperature`/`Isotonic` vs failed `Beta`), `score` rubric regression suite, Learning Lab MVP (`#view-learning_lab`), and flagship [`customer_support_intelligence.rs`](file:///D:/herd/alr/crates/alr-cli/examples/customer_support_intelligence.rs).
4. **Security Hardening, CPU & Paired HTTP Performance, Packaging & Reconciliations**: [`v5-security-and-performance.md`](file:///D:/herd/alr/docs/reports/v5-security-and-performance.md)
   - HTTP body limits (`413`), token-window RPS rate limiting (`429 + Retry-After`), concurrency (`503`), timeouts (`408`), CPU benchmarks (`69 µs` sparse vs `13.79 ms` E5 single query), paired HTTP ON/OFF `24,000`-request run (`0` failed), `--no-default-features` ONNX gate, CI release workflow, and V3–V4 reconciliations.

---

## 4. Key Negative Results & Disclosed Limitations

Preserving V4's non-negotiable engineering standard, every strategy that degraded metrics or exposed edge-case risks is documented rather than tuned around:

1. **Noisy few-shot distillation hurts when teacher confidence is diffuse**: Distilling an uncertain 10-shot E5 teacher over unlabeled Banking77/CLINC150 queries without strict acceptance gating pushed sparse accuracy down (`61.07%` vs `68.70%` supervised lexical on Banking77; `70.13%` vs `76.40%` on CLINC150). Under high class cardinality (`77–150` classes), `max_p >= 0.45` rejected uncertain unlabeled samples (`0` kept) rather than corrupting weights.
2. **Multi-skill closed-world softmax causes extreme false acceptance**: Combining 7 single-domain Banking77 skills without a negative boundary accepted **`87.03%`** of near-topic non-target banking queries and **`74.00%`** of CLINC OOS queries. Training with explicit `__background__` negatives cut those rates by `-62.67` and `-48.00` percentage points, though residual `24%–26%` false acceptance shows that composition across sibling intents should add OOD prototype distance checks alongside softmax probabilities.
3. **1-layer MLP and unvalidated calibrators are fragile in pure Rust SGD**: Fixed-LR 1-layer dense MLPs collapsed on 150-class CLINC150 (`0.67%` vs `96.93%` convex linear), `Beta` calibration catastrophically misfit L2-regularized probabilities (`NLL 1.766–5.299`), and `Platt` spiked on narrow sparse logit ranges (`NLL 1.943` CLINC / `5.803` ASSIN 2). Validation selection across `[Identity, Temperature, Platt, Isotonic, Beta]` catches these divergences before deployment.
4. **Pretrained encoder overlap & NLI template limits**: Public encoders (`e5-small`, `minilmv2-l6-mnli`) may have encountered public paraphrases during upstream pretraining; validation improvements reflect public benchmark generalization rather than proprietary blind sets. Meanwhile, NLI zero-shot hypothesis formulation did not rescue rule-based Kit-JEV `Noul` policy checks (`AUC 0.557–0.581`), validating V5's task router splitting deterministic predicates from lexical/entailment checks.
5. **Local security scan availability**: `cargo-audit` and `cargo-deny` binaries are not installed on this local Windows workstation; dependency auditing (`cargo audit`) is configured as a CI step inside [`.github/workflows/release.yml`](file:///D:/herd/alr/.github/workflows/release.yml).

---

## 5. Architecture Delivered in V5

- **External Datasets & Structural Isolation**: [`external_datasets.rs`](file:///D:/herd/alr/crates/alr-models/src/external_datasets.rs) (`DatasetStore`, `DevDatasetBundle`, `Assin2DevBundle`, `sealed_final_eval::FinalEvalHandle`), CLI `alr datasets {list,inspect,download,import,verify}`.
- **Trainable Classifiers, Distillation, Active Learning & Retention**:
  - [`classifiers.rs`](file:///D:/herd/alr/crates/alr-models/src/classifiers.rs): `SparseLinearClassifier` (`fit` + `fit_distilled` with `SparseDistillSpec`), `DenseLinearClassifier`, `DenseMlpClassifier`, `NearestExampleClassifier`, `MultiPrototypeClassifier`, active query strategies (`margin`, `hybrid_uncertainty_diversity`, `representative_cluster`, `diversity`, `uncertainty`, `random`).
  - [`learner.rs`](file:///D:/herd/alr/crates/alr-models/src/learner.rs): `FeatureMaskMode::{FullMask, SelectiveMask, NoneRaw, DualChannel}` (`tokenize` preserved on security paths), `EvictionPolicy::ClassBalancedReservoir` with byte-budget enforcement (`max_bytes`, `estimated_bytes()`).
- **Persistent Compiled Knowledge Runtime & Unified Decision Path**:
  - [`knowledge.rs`](file:///D:/herd/alr/crates/alr-models/src/knowledge.rs) & [`compiled_store.rs`](file:///D:/herd/alr/crates/alr-models/src/compiled_store.rs): Schema V2 skills, strict recursive teacher proposal allowlisting, atomic per-tenant storage, SHA-256 verification, lifecycle management (`validate`, `activate`, `rollback`, `revoke`), `MultiSkillExecutor` (`evaluate` + `evaluate_loaded`).
  - [`decision_runtime.rs`](file:///D:/herd/alr/crates/alr-models/src/decision_runtime.rs): `UnifiedDecisionService`, `DecisionBudgetProfile::{Minimal, Fast, Balanced, Accurate, Adaptive}`, `CascadeRoutePlan`, enforcing `action_authorized == false` across all surfaces (`alr decide`, `POST /v1/systemone`, MCP `alr.decide`, and [`systemone.rs`](file:///D:/herd/alr/crates/alr-agent/src/systemone.rs)).
  - [`noul_router.rs`](file:///D:/herd/alr/crates/alr-models/src/noul_router.rs): `NoulTaskType`, `route_noul_task`, `formulate_hypotheses`, and `NoulBinaryDomainClassifier`.
- **Operations, Learning Lab & Integrations**:
  - [`http_security.rs`](file:///D:/herd/alr/crates/alr-cli/src/http_security.rs): Body size cap (`413`), token-window RPS limiter (`429 + Retry-After`), concurrency semaphore (`503`), request timeout (`408`), security headers, constant-time API key check.
  - [`learning_lab.rs`](file:///D:/herd/alr/crates/alr-cli/src/learning_lab.rs) & `#view-learning_lab` in [`playground_server.rs`](file:///D:/herd/alr/crates/alr-cli/src/playground_server.rs).
  - [`alr-semantic/Cargo.toml`](file:///D:/herd/alr/crates/alr-semantic/Cargo.toml): optional `onnx` feature (`--no-default-features` compiles cleanly).
  - [`examples/integrations/`](file:///D:/herd/alr/examples/integrations/): Python, TypeScript, PHP, Rust, and cURL clients + [`customer_support_intelligence.rs`](file:///D:/herd/alr/crates/alr-cli/examples/customer_support_intelligence.rs).

---

## 6. Verification Record (Post-Final-Edit Checks)

Every verification check below was executed after final code modifications and observed directly:

| Check Command | Result Summary |
|---|---|
| `cargo fmt --all -- --check` | **Passed** (exit `0`) |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | **Passed** (exit `0`, zero clippy warnings) |
| `cargo check -p alr-semantic --no-default-features` | **Passed** (exit `0`, compiles without ONNX dependencies) |
| `cargo test --workspace --no-fail-fast` | **Passed** (exit `0`): **`639 passed; 0 failed; 1 ignored`** across `116` test/doctest targets (ignored: `test_systemone_native_decision_latency` in [`phase34_jev_and_agentscope_supremacy_tests.rs`](file:///D:/herd/alr/tests/phase34_jev_and_agentscope_supremacy_tests.rs), explicitly marked `#[ignore]` for `--release` wall-clock benchmarking). Includes V5 targets: `v5_dataset_isolation_tests` (`3/3`), `v5_security_and_persistence_tests` (`5/5`), `v5_score_regression` (`3/3`), `v5_http_security_tests` (`3/3`), `v5_learning_lab_tests` (`1/1`), `v5_rest_mcp_parity_tests` (`2/2`), and `alr_models` lib (`62/62`). |
| `cargo run -p alr-cli --release -- datasets verify` | **Passed** (exit `0`): verified raw manifests & isolated final eval for `assin2` (`3` files), `banking77` (`3` files), `clinc150` (`2` files). |
| `cargo run -p alr-cli --release -- decide --input examples/integrations/rust/sample_request.json --risk financial` | **Passed** (exit `0`): predicted `transaction_charged_twice`, `89 µs`, `calibration.status = "calibrated"`, `decision_confidence = 0.9619820703219412`, `action_authorized = false`. |
| Integration script sanity checks | `python examples/integrations/python/client.py --dry-run` (exit `0`), `php examples/integrations/php/client.php --dry-run` (exit `0`), `node --experimental-strip-types` module load on [`client.ts`](file:///D:/herd/alr/examples/integrations/typescript/client.ts) (`exports: [decideMcp, decideRest]`, exit `0`; `tsc` CLI not installed locally). |
