# Evolution Tracker

Last updated: 2026-11-27 (V4)
Revision: `5e8dc46` · V4 worktree snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3` · engine `alr-semantic-v4`

Status vocabulary: **validated** (implemented and checked), **partial**,
**not implemented**, **not tested**, **blocked**, **rejected** (measured and
reverted), **hypothesis**.

## 1. Current round (cognitive evolution)

| # | Work | Status | Evidence |
| :--- | :--- | :--- | :--- |
| 1 | Baseline reproduced in 10 cold processes | **validated** | `docs/reports/cognitive-baseline.md`, `data/audit/determinism/` |
| 2 | Artifact determinism (sorted serialization) | **validated** | `test_engine_output_is_byte_identical_across_runs` |
| 3 | Frozen dev/holdout split with integrity hash | **validated** | `data/splits/kit-jev-v1.json`, `test_frozen_split_is_complete_disjoint_and_tamper_evident` |
| 4 | Cognitive metrics (F1, Brier, ECE, AURC, ordinal) | **validated** | `crates/alr-models/src/cognitive.rs`, 6 unit tests |
| 5 | Error taxonomy + per-case records | **validated** | `docs/reports/error-analysis.md` |
| 6 | `Noul` predicate extraction + evidence state | **validated** | dev 341 → 507 correct; holdout 170 → 247 |
| 7 | `Noul` negation handling | **validated** | `test_noul_reads_negation_before_the_predicate` |
| 8 | `Noul` quoted-example stripping | **validated** | `test_noul_does_not_treat_question_examples_as_evidence` |
| 9 | `Noul` specificity gate | **validated (trade-off)** | `docs/reports/semantic-engine-evaluation.md` §2.3 |
| 10 | `Choice` IDF between options | **partial** (+7 checks) | same report §3 |
| 11 | `Choice` order invariance | **validated** | `test_choice_is_invariant_to_option_order` |
| 12 | `Score` monotonicity | **validated** | `test_score_is_monotonic_under_stronger_evidence` |
| 13 | UTF-8 crash on long accented state | **validated** (fixed) | `first_decision` example |
| 14 | `evaluate_with_trace` diagnostic API | **validated** | `test_trace_exposes_strategy_and_evidence_state` |
| 15 | Calibration (ECE/Brier/risk-coverage) measured | **validated** | `docs/reports/calibration-report.md` |
| 16 | Calibrator fitted (temperature/isotonic) | **not implemented** | — |
| 17 | Prefix morphology matching | **rejected** | dev 191 → 175 correct |
| 18 | IDF between `Score` levels | **rejected** | holdout 96.2% → 76.9% |
| 19 | Few-shot prototype learner | **validated** | `crates/alr-models/src/learner.rs`, 5 unit tests |
| 20 | Validated skill lifecycle + revocation | **validated** | `docs/reports/retention-and-transfer.md` §3 |
| 21 | ALR Learning Benchmark (A/B/C/D/E/F) | **validated** | `docs/reports/learning-generalization.md` |
| 22 | Few-shot curve (1…50 examples) | **validated** | same report §2 |
| 23 | OOD abstention on unrelated text | **partial** (8 samples) | same report §4 |
| 24 | Teacher economy with validated skills | **partial** (simulated teacher) | same report §5 |
| 25 | Bounded memory / eviction / real forgetting test | **not implemented** | — |
| 26 | Predicate-centered (verb phrase) extraction | **hypothesis** | `error-analysis.md` §6 |
| 27 | Embeddings/reranker for `Choice` | **hypothesis** | `accuracy-latency-pareto.md` §4 |
| 28 | Playground Learning Lab (visual before/after) | **not implemented** | — |
| 29 | HTTP throughput re-measured after engine change | **not tested** | old figures labelled pre-change |
| 30 | Cognitive red-team (memory/teacher poisoning) | **not tested** | `docs/reports/cognitive-security.md` §3 |
| 44 | Shared `true`/`false` criteria tokens dropped | **validated** | `phase28_typed_judge_playground_tests`, dev 507 → 511 |
| 45 | English-only policy for code, tests and docs | **in progress** | `AGENTS.md` §2.1; new artifacts comply, legacy comments migrated when a file is edited |

## 1b. V3 round — calibrated semantic intelligence

| # | Work | Status | Evidence |
| :--- | :--- | :--- | :--- |
| 46 | 1,287 vs 1,291 reconciled (two engine builds) | **validated** | `docs/reports/v3-metric-integrity.md` §1 |
| 47 | Metric invariants enforced in code + tests | **validated** | `SplitEvaluation::check_invariants`, `evaluation_invariants_hold` |
| 48 | Canonical run artifact (run_id, SHA, dataset hash, toolchain) | **validated** | `examples/v3_runner.rs` |
| 49 | Score MAE scored against `0.0` on array keys | **validated (fixed)** | MAE 1.327 → 0.797, Spearman 0.165 → 0.233 |
| 50 | Transfer "100% accuracy" claim corrected to 66.7% | **validated** | `retention-and-transfer.md` §2 |
| 51 | V2 partitions dev/calibration/validation/sealed | **validated** | `data/splits/kit-jev-v2.json`, integrity `78b2d844…` |
| 52 | Sealed holdout guard + access log | **validated (procedural)** | `ALR_ALLOW_SEALED`, `data/audit/sealed-access.log` |
| 53 | Calibration module (5 methods, monotonicity guard) | **validated** | `alr-models/src/calibration.rs`, 8 unit tests |
| 54 | Fitted, versioned calibration artifacts | **validated** | `models/calibration/{manifest,noul,choice,score}-v1.json` |
| 55 | ECE reduction measured on three partitions | **validated** | 22.6→11.5 / 17.7→14.7 / 18.6→13.2 |
| 56 | ECE below 10% target | **not met** | best 11.5% (dev) |
| 57 | Bounded memory with 4 eviction policies | **validated** | `BoundedExampleStore`, `v3-bounded-memory.json` |
| 58 | Real forgetting under capacity pressure | **validated** | cap 32: FIFO 40% forgetting vs diversity 0% |
| 59 | Cognitive-security tests (7) | **validated** | `tests/v3_semantic_integrity_tests.rs` |
| 60 | HTTP benchmark re-run (c=1/10/50/100) | **validated** | `data/audit/v3-http-c*.json`, 0 failures |
| 61 | Entity dominance in prototype learning | **validated (finding)** | `v3-bounded-memory.md` §5 |
| 62 | Embeddings / NLI / reranker ablation | **blocked** | no local model artifact, no registry access |
| 63 | Learning on licensed real-world corpus | **not implemented** | synthetic only |
| 64 | Calibration wired into decision gates | **not implemented** | reporting only, by design |
| 65 | Learning Lab UI | **not implemented** | — |
| 66 | Binaries, GHCR image, SBOM, checksums | **blocked / not implemented** | no daemon, no CI release workflow |
| 67 | `cargo audit` / `cargo deny` | **blocked** | tools unavailable |
| 68 | Rate limiting / TLS / request size caps | **not implemented** | `v3-release-readiness.md` §2 |

## 1b. V4 round (semantic intelligence and production calibration)

| # | Work | Status | Evidence |
| :--- | :--- | :--- | :--- |
| 69 | Snapshot reconciliation + deterministic dirty-tree id | **validated** | `scripts/snapshot_id.sh`, README, `v4-final-report.md` |
| 70 | README benchmark consistency (16,000 vs 20,000 requests) | **validated** | README §Reproducible Benchmarks |
| 71 | e5-small + MiniLMv2 NLI acquired, pinned, SHA-256 verified | **validated** | `models/semantic/*/manifest.json`, `alr models verify` |
| 72 | Model manager (`list/inspect/verify/download/import/remove`) | **validated** | `crates/alr-semantic/src/store.rs`, `alr models` |
| 73 | Native CPU ONNX encoder + NLI backend | **validated** | `crates/alr-semantic`, `examples/smoke.rs` |
| 74 | Numerical equivalence with Python reference | **validated** | 3e-8 embeddings, 7e-8 NLI, `v4-model-artifacts.md` |
| 75 | Choice: all-option semantic ranking | **rejected** | dev 28.2% vs 53.0% lexical |
| 76 | Choice: hybrid lexical+semantic | **rejected** | dev +0.8 pt, validation −1.4 pt |
| 77 | Choice: NLI rerank of lexical top-3 | **rejected** | dev 27.0%, log loss 4.96 |
| 78 | Choice candidate recall (R@1/3/5/10) measured | **validated** | 51.1 / 83.7 / 94.6 / 100% |
| 79 | Noul: NLI escalation on lexical abstentions | **partial** | coverage 76→86% dev, accuracy flat; 75% target **not met** |
| 80 | mDeBERTa reference model comparison | **validated (negative)** | AUC 0.532 vs 0.603 — not adopted |
| 81 | Calibration applied in the serving path | **validated** | `/v1/systemone` envelope, `decision_runtime` tests |
| 82 | Calibration artifact integrity + engine compatibility | **validated** | reject on corrupt/incompatible/monotone failure |
| 83 | Entity-independent learning (masking) | **validated** | 7 tests in `tests/v4_entity_learning.rs` |
| 84 | Knowledge compiler slice | **partial** | `crates/alr-models/src/knowledge.rs`, 5 tests, no end-to-end eval |
| 85 | Cognitive security regressions (deletion authorization) | **validated** | `tests/v4_security_and_semantics.rs` (10 tests) |
| 86 | External datasets (Banking77/CLINC150/MASSIVE) | **blocked** | licenses read, not imported — `v4-independent-evaluation.md` |
| 87 | Sealed final partition | **spent** | executed once by the v4_noul runner (19/60 checks, no tuning used it); runners now skip it — `v4-independent-evaluation.md` §3.1 |
| 88 | Learning Lab MVP | **not implemented** | — |
| 89 | Distribution (multiarch release, SBOM) | **not implemented** | unchanged from V3 |

## 1c. V5 round (distillation, external evaluation, compiled skills, and hardening)

| # | Work | Status | Evidence |
| :--- | :--- | :--- | :--- |
| 90 | External datasets (Banking77, CLINC150, ASSIN 2) SHA-256 verified | **validated** | `alr datasets verify`, `data/datasets/manifests/*.json` |
| 91 | Structural evaluation isolation (`DevDatasetBundle` vs `FinalEvalHandle`) | **validated** | `crates/alr-models/tests/v5_dataset_isolation_tests.rs` (3/3 pass) |
| 92 | Baselines B0–B9 & 5-seed learning curves (Banking77 + CLINC150) | **validated** | `v5_intent_suite.rs`, `data/audit/v5/v5-baselines-curves.json` |
| 93 | Supervised semantics (k-NN, multi-proto, C-tuned LogReg, E5+Sparse hybrid) | **validated** | Hybrid `92.4%` Banking77 / `96.7%` CLINC150 (`v5-semantic-ablations.json`) |
| 94 | Knowledge distillation (full E5 teacher -> `0`-ONNX sparse student) | **validated** | `+1.8%` B77 (`90.7%`), `+3.5%` CLINC (`94.7%`); negative 10-shot noisy KD disclosed (`v5-distillation.json`) |
| 95 | ASSIN 2 Brazilian Portuguese entailment & similarity | **validated** | `NoulBinaryDomainClassifier` `87.8%` (`AUC 0.951`, `189 us`) vs NLI `80.4%` (`v5-noul-assin2.json`) |
| 96 | Kit-JEV Noul task routing & hypothesis formulations | **validated** | `TaskRoutedHybrid` Val+Holdout `42.7%->60.8%` (`AUC 0.613`), `NoulTaskType` router |
| 97 | Persistent `CompiledSkillStore` (V2 schema, SHA-256, rollback, revocation) | **validated** | `v5_security_and_persistence_tests.rs` (5/5 pass), `v5-multiskill-banking.json` |
| 98 | Unified calibration (`UnifiedDecisionService`), REST/MCP/CLI parity & external CIs | **validated** | `v5_rest_mcp_parity_tests.rs` (2/2 pass), `v5-calibration-eval.json` |
| 99 | Adaptive cascade (`DecisionBudgetProfile`) & active learning | **validated** | `v5-adaptive-cascade.json` (`97%` E5 saved B77; `-80 pts` OOS FAR CLINC), `v5-active-learning.json` |
| 100 | Byte-bounded retention (`ClassBalancedReservoir`) & masking ablation | **validated** | `v5-retention.json` (`150/150` CLINC classes retained), `v5-masking-ablation.json` |
| 101 | Score regression & HTTP hardening (`413`, `429`, `503`, `408`) | **validated** | `v5_score_regression.rs` (3/3 pass), `v5_http_security_tests.rs` (3/3 pass) |
| 102 | Learning Lab MVP, flagship example, polyglot clients & CI release matrix | **validated** | `v5_learning_lab_tests.rs`, `customer_support_intelligence.rs`, `.github/workflows/release.yml` |
| 103 | Paired HTTP benchmarks (ON vs OFF) & optional `--no-default-features` ONNX gate | **validated** | `v5-http-paired-summary.json`, `cargo check -p alr-semantic --no-default-features` |

## 1d. V6 round (continuous intelligence, knowledge consolidation, and production certification)

| # | Work | Status | Evidence |
| :--- | :--- | :--- | :--- |
| 104 | Reconstructed V5 baseline freeze & comparability audit + isolation guard tests | **validated** | `models/frozen/v5/submission-manifest.json`, `data/audit/v6/v5-comparability-audit.json`, `v6_final_eval_isolation_tests.rs` |
| 105 | Maintainer single-shot `final_test` execution (`3,080` / `5,500` / `2,448`) | **pending maintainer** | `cargo run -p alr-cli --release -- final-eval --manifest models/frozen/v5/submission-manifest.json` |
| 106 | Open-world quantile rejection (`24.36% -> 3.01%/5.37%` near-topic FAR; CLINC `20% -> 10%` FAR, `0.968` AUROC) & 10-cat stress suite | **validated** | `v6_open_world_and_hierarchy.rs`, `data/audit/v6/v6-open-world.json` (40% ambig / 25% neg FAR disclosed) |
| 107 | Flat vs hierarchical routing (`3.76x` RAM savings, `59x` local domain update vs flat `90.87%` ID winner) | **validated** | `v6-hierarchical-routing.json` |
| 108 | Low-shot selective curriculum KD (`1..50` shots x 3 seeds, `0` CLINC neg runs vs `-9.5%` unfiltered KD) | **validated** | `v6_low_shot_suite.rs`, `data/audit/v6/v6-low-shot-distillation.json` |
| 109 | Longitudinal 5-batch CLINC150 continuous learning (shadow governance, `-26.9%` oracle calls, sharpened KD `79.2%` vs collapsed `55.5%`) | **validated** | `v6_continuous_learning.rs`, `data/audit/v6/v6-continuous-learning.json` |
| 110 | `ALRCS1` binary compression (`f16 75%` `7.1 MB / 90.52% / 10x load`; `int8 50%` `3.6 MB / 12.9 MB`) & shared-head revocation | **validated** | `compression.rs`, `v6-knowledge-compression.json`, `v6-knowledge-composition.json` |
| 111 | Strict total-memory retention (`store+model+meta <= 64KB..16MB`, 70/70 fwd/rev runs, `86.5%` @ 4MB) & 8-scenario drift self-correction (`0` false alarms, auto rollback) | **validated** | `drift.rs`, `v6-retention-budgets.json`, `v6-drift-self-correction.json` |
| 112 | Deterministic Kleene `Noul` (`18/18`, `4/4` abstentions) & PAVA ordinal `Score` on ASSIN2 STS (`MAE 0.385, rho 0.807, Exact 74.2%`) | **validated** | `noul_predicates.rs`, `v6-noul-deterministic.json`, `v6-score-ordinal.json` |
| 113 | Real CPU `e5-small` ONNX vs sparse/cache cascade (`p50 115–140 us`, `0%` CLINC OOS FAR) & compute break-even (`~100k` queries) | **validated** | `decision_runtime.rs`, `v6-adaptive-runtime.json`, `v6-teacher-economics.json` |
| 114 | Column-CSR `IndexedSharedSkillBank` (`216 -> 88 -> 36 us` p50, `21,367 req/s`) & disjoint stress calibration (`multiclass_temp` ECE `0.0099–0.0204`) | **validated** | `v6-performance-certification.json`, `v6-calibration-robustness.json` |
| 115 | Concurrency, crash `.part`, tampering & HTTP hardening (`413`/`429`/timeout) + Learning Lab V2 | **validated** | `tests/v6_security_certification_tests.rs`, `tests/v5_learning_lab_tests.rs`, `learning_lab.rs` |
| 116 | Minimal `--no-default-features` binary (`23.39 MB`, `0` ONNX crates), CycloneDX/SPDX SBOMs (`391` crates), live polyglot+Laravel SDKs & flagship demo | **validated** | `v6-release-verification.json`, `v6-polyglot-verification.json`, `v6-flagship-demo.json`, `alr-v6.{cdx,spdx}.json` |

## 2. Carried over from the previous audit (unchanged)

| # | Work | Status | Evidence |
| :--- | :--- | :--- | :--- |
| 31 | Qdrant tenant-safe delete | **validated** | `crates/alr-memory/src/qdrant.rs` |
| 32 | Loopback bind for Playground/MCP | **validated** | runtime log, `/health` |
| 33 | Preset shortcut removed from default path | **validated** | `demo()` only |
| 34 | Fabricated VLM/compliance claims removed | **validated** | CLI + tests |
| 35 | Release-gated wall-clock performance test | **validated** | 4.69 µs |
| 36 | `alr doctor` | **validated** | command output |
| 37 | Dependency scanning (`cargo audit`/`deny`) | **not run** | tools not installed |
| 38 | HTTP rate limiting | **not implemented** | `security-report.md` |
| 39 | TLS termination documented/tested | **not tested** | — |
| 40 | Docker build + non-root + volume restore | **blocked** | Docker daemon unavailable |
| 41 | Multiarch release, SBOM, provenance | **not implemented** | `distribution-report.md` |
| 42 | SDKs (Python/TS/PHP) | **partial** (examples only) | `compatibility-report.md` |
| 43 | Docs site (mdBook/VitePress) | **not implemented** | — |
| 44 | Launch kit / channel posts | **not implemented** | — |

## 3. Rules for updating this file

- Do not mark work validated without a command output or artifact path.
- Do not mark blocked work as failed or passed; say **blocked** and name the
  dependency.
- Do not tune on the frozen holdout. Every semantic change needs a development
  split and a one-time holdout report.
- When a change is measured and reverted, keep the row as **rejected** with the
  numbers. The next agent should not repeat it.
