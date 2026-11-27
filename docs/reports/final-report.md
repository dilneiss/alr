# Final Report — Audit and First Repair Pass

Date: 2026-11-27  
Base revision: `64a3d4f`  
Working tree: audit changes are uncommitted unless the maintainer commits them.

## 1. Initial vs final state

| Dimension | Initial | Final |
| :--- | :--- | :--- |
| Tests | 533 passed, 1 failed | **536 passed, 0 failed, 1 ignored (release-only)** |
| Clippy | 0 warnings | **0 warnings** |
| Formatting | gate disabled, 61 diffs | **clean; CI gate enabled** |
| Qdrant delete | tenant ignored | **tenant + IDs filter, tested** |
| Default bind | `0.0.0.0` | **`127.0.0.1`, opt-in override** |
| Kit result | 702/1,431, non-deterministic | **511 correct, 527 abstained, 393 incorrect; 56.5% on 63.2% coverage; deterministic** |
| Performance test | failed in debug | **release-gated; 4.69 µs release** |
| Benchmark honesty | hard-coded VLM speedup/compliance | **removed; local measurement only** |
| Onboarding | no doctor command | **`alr doctor`** |
| Docker | root, all interfaces, no lock | **non-root, loopback, `--locked`; build unverified** |

## 2. Files changed

Core:
- `crates/alr-memory/src/qdrant.rs` — tenant-scoped delete and unit test.
- `crates/alr-cli/src/playground_server.rs` — bind resolver, security warning, UI coverage metrics.
- `crates/alr-cli/src/main.rs` — MCP bind helper usage, `doctor`, honest `benchmark-vlm` output.
- `crates/alr-models/src/jev_playground.rs` — deterministic Choice scoring/tie-break.
- `crates/alr-cli/src/kit_jev.rs` — abstention-aware scoring, coverage, UI text.
- `tests/kit_jev_100_tests.rs` — determinism/abstention regression test.
- `tests/phase34_jev_and_agentscope_supremacy_tests.rs` — release-gated performance test.
- `crates/alr-cli/examples/kit_diagnose.rs` — read-only mismatch diagnostic.

Distribution/CI/docs:
- `Dockerfile`, `docker-compose.yml`, `.github/workflows/ci.yml`.
- `README.md`, `docs/compatibility.md`, `docs/benchmarks.md`.
- `docs/audit/initial-audit.md`, `docs/EVOLUTION_TRACKER.md`, `docs/reports/*`.
- Formatting-only changes in several test/source files.

Artifacts: `data/audit/` contains raw logs, Kit diagnostics and benchmark JSON.

## 3. Tests added

| Test | Purpose |
| :--- | :--- |
| `delete_filter_requires_tenant_and_ids` | prevents cross-tenant Qdrant deletion |
| `test_kit_metrics_are_deterministic_and_separate_abstention` | stable metrics; abstention not counted as a hit |
| Release-gated `test_systemone_native_decision_latency` | keeps a meaningful timing check without false debug failures or external comparisons |

## 4. Measured results

- Kit-JEV: 83/83 models, 2,053 questions, 1,431 checks; 511 correct, 527 abstained, 393 incorrect;
  coverage 63.2%; decided accuracy 56.5%; raw agreement 35.7%.
- Internal decision: 2.0 µs p50 (mean 2.1 µs over 3 runs).
- HTTP 10k, c=1: 0.35 ms p50, 2,720.9 req/s, 0 failures.
- HTTP 10k, c=50: 10.03 ms p50, 4,660.7 req/s, 0 failures.
- Engine time: 17–21 µs p50.
- Tests: 536 passed; Clippy and formatting clean.

## 5. What was not achieved

- 70/85/95/98% semantic agreement: **not achieved**. The honest baseline is 56.5% on 63.2% coverage.
- Frozen holdout and full calibration metrics (Brier, ECE, log loss, macro-F1): **not implemented**.
- Teacher-assisted learning proof and cost reduction: **not measured**.
- Docker build/runtime, live Qdrant, ARM64/macOS: **not tested**.
- Dependency vulnerability scan: **not run** (tools absent).
- Playground redesign, SDKs, docs site, release artifacts, launch kit: **not implemented**.
- JEV Cloud comparison: **blocked by credentials**; no claim is made.

## 6. Decisions and rationale

- Abstention is a first-class outcome. Treating 0.5 as “yes” inflated agreement and hid uncertainty.
- Determinism is a prerequisite for evaluation. Tie-breaking by name and ordered maps remove
  process-dependent answers.
- No heuristic was tuned to the Kit key. The next semantic change requires a frozen holdout.
- The benchmark command reports only what it measures. External latency/cost claims were removed.
- Docker and network defaults favor loopback; exposure is an explicit opt-in with a warning.

## 7. Remaining risks

1. Low `Noul` coverage (14.3%) and modest Choice accuracy (52.9%).
2. Preset memorization is now confined to `demo()`; the default/API path is honest and regression-tested.
3. No rate limiting or dependency scanning.
4. Docker and cross-platform release paths unverified.
5. Docs still contain legacy illustrative comparisons in historical files; they are labeled as
   illustrative but should be consolidated.

## 8. Recommended next milestone

A **semantic evaluation milestone**, not a launch: freeze a holdout, instrument provenance, improve
`Noul` evidence extraction and Choice normalization without touching the holdout, then publish
accuracy, coverage, calibration and regression results. Distribution and marketing should wait for
that evidence.
