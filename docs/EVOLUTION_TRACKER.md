# Evolution Tracker

Last updated: 2026-11-27
Revision: `8044762` + uncommitted cognitive-evolution worktree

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
