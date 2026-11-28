# ALR V5 Report — Security Hardening, Operational Benchmarks & Documentation Integrity

**Date**: 2026-11-28  
**Scope**: Cognitive/HTTP security (§20), inference/learning & paired HTTP ON/OFF benchmarks (§21), optional ONNX packaging (§27), and V3–V4 documentation reconciliation (§24).

---

## 1. Security Hardening Summary (§20)

| Layer | Implemented Protections | Verification Evidence |
|---|---|---|
| Dataset Isolation (§6) | Structural split `DevDatasetBundle` vs `sealed_final_eval::FinalEvalHandle`; rejects `dev_export` paths, omits labels in `UnlabeledEvalItem`, forbids `final_test`/`test.*` inside `dev_export` | [`v5_dataset_isolation_tests.rs`](file:///D:/herd/alr/crates/alr-models/tests/v5_dataset_isolation_tests.rs) (3/3 pass) |
| Teacher Compiler (§11, §20) | Strict recursive key allowlist, executable-key blocking (`script`, `command`, `<script>`), `MAX_PROPOSAL_BYTES = 2 MiB`, caller capability ceiling | [`v5_security_and_persistence_tests.rs`](file:///D:/herd/alr/crates/alr-models/tests/v5_security_and_persistence_tests.rs) (5/5 pass) |
| Artifact Persistence (§11, §20) | SHA-256 integrity checks, cross-tenant path checks, `validate_safe_id` traversal block, rollback & permanent global revocation | [`v5_security_and_persistence_tests.rs`](file:///D:/herd/alr/crates/alr-models/tests/v5_security_and_persistence_tests.rs) |
| Probabilistic Auth Guard | `DecisionEnvelope::action_authorized` is always `false`; raw `tokenize()` isolated from `mask_entities()` | [`v5_rest_mcp_parity_tests.rs`](file:///D:/herd/alr/tests/v5_rest_mcp_parity_tests.rs) (2/2 pass) |
| HTTP Middleware (§20) | Request body limit (`DefaultBodyLimit` default `1 MiB` -> `413`), token-window RPS rate limiter (`429 + Retry-After`), concurrency semaphore (`503`), request timeout (`408`), security headers (`nosniff`, `SAMEORIGIN`), constant-time Bearer `ALR_API_KEY` | [`http_security.rs`](file:///D:/herd/alr/crates/alr-cli/src/http_security.rs), [`v5_http_security_tests.rs`](file:///D:/herd/alr/tests/v5_http_security_tests.rs) (3/3 pass) |
| Dependency Audit | Wired `cargo audit` step into [`.github/workflows/release.yml`](file:///D:/herd/alr/.github/workflows/release.yml); `cargo-audit`/`cargo-deny` binaries are not installed in this local Windows workstation environment | Reported honestly as CI-gated only |

---

## 2. Inference & Learning CPU Benchmarks (§21)

Runner: [`v5_perf_bench.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_perf_bench.rs) (release build, CPU-only, Banking77 `6,967` train / `1,572` val queries) | Audit: [`v5-perf-bench.json`](file:///D:/herd/alr/data/audit/v5/v5-perf-bench.json)

| Engine / Component | Train / Reload Time | p50 Latency | p95 Latency | p99 Latency | Throughput (QPS) | Footprint |
|---|---:|---:|---:|---:|---:|---:|
| `PrototypeLearner` (77-way) | 100.2 ms | 141 µs | 402 µs | 721 µs | 5,529 req/s | TF-IDF prototypes |
| `SparseLinearClassifier` student (77-way) | 13,641 ms | **69 µs** | **187 µs** | **317 µs** | **11,397 req/s** | 14.97 MB (`f32`) |
| `CompiledSkillStore` (7 persisted + calibration) | 163.6 ms reload+verify | 528 µs | 1,760 µs | 2,388 µs | 1,460 req/s | SHA-256 verified |
| `DenseLinearClassifier` head (384d, excl. E5) | < 100 ms | 0 µs | 1 µs | 1 µs | > 1M req/s | 118 KB (`f32`) |
| `e5-small` ONNX CPU (single query, n=64) | — | **13.79 ms** | 19.76 ms | 24.93 ms | 68.1 req/s | ONNX FP32 |
| `e5-small` ONNX CPU (batch=64) | — | 17.34 ms/text (1,109.7 ms total) | — | — | ~57.7 texts/s | — |
| `minilmv2-l6-mnli` ONNX CPU (single pair, n=64) | — | **9.46 ms** | 14.12 ms | 22.42 ms | 97.4 pairs/s | ONNX FP32 |
| `minilmv2-l6-mnli` ONNX CPU (batch=64) | — | 11.15 ms/pair (713.8 ms total) | — | — | ~89.7 pairs/s | — |

**Key takeaway**: The distilled sparse student executes **~200x faster** at median (`69 µs` vs `13.79 ms`) than single-query ONNX E5 inference on the same CPU.

---

## 3. Paired HTTP Benchmark: Calibration ON vs OFF (`c = 1, 10, 50, 100`) (§21)

Tool: [`benchmark_http.mjs`](file:///D:/herd/alr/scripts/benchmark_http.mjs) | Audit: [`v5-http-paired-summary.json`](file:///D:/herd/alr/data/audit/v5/v5-http-paired-summary.json)  
Workload: `3,000` measured requests + `300` warmup requests per point against release `alr playground` on loopback (`ALR_CALIBRATION_DIR=models\calibration` vs disabled). **0 failed requests across all 24,000 measured HTTP calls.**

| Concurrency | Calibration ON p50 | Calibration OFF p50 | Calibration ON p95 | Calibration OFF p95 | Calibration ON QPS | Calibration OFF QPS | Engine p50 ON / OFF |
|---:|---:|---:|---:|---:|---:|---:|---:|
| `c = 1` | **0.418 ms** | **0.380 ms** | 0.598 ms | 0.626 ms | 2,267.6 req/s | 2,421.2 req/s | 19.0 µs / 19.0 µs |
| `c = 10` | 3.984 ms | 2.533 ms | 8.229 ms | 4.971 ms | 2,240.5 req/s | 3,593.0 req/s | 31.0 µs / 22.0 µs |
| `c = 50` | 11.967 ms | 13.784 ms | 19.055 ms | 23.415 ms | **3,881.3 req/s** | 3,484.2 req/s | 27.0 µs / 25.0 µs |
| `c = 100` | 26.945 ms | 21.923 ms | 38.569 ms | 40.220 ms | 3,667.3 req/s | **4,082.7 req/s** | 27.0 µs / 24.0 µs |

At `c = 1`, verified calibration adds **`+0.038 ms` (`38 µs`)** end-to-end HTTP overhead (`0.380 ms -> 0.418 ms`), keeping engine compute at `19 µs` and total loopback p95 under `0.63 ms`.

---

## 4. Packaging, Optional ONNX Gate & Documentation Reconciliation (§24, §27)

- **Optional ONNX feature gate**: [`crates/alr-semantic/Cargo.toml`](file:///D:/herd/alr/crates/alr-semantic/Cargo.toml) now exposes `default = ["onnx"]`, `onnx = ["dep:ort", "dep:tokenizers", "dep:ndarray"]`. Running `cargo check -p alr-semantic --no-default-features` compiles cleanly with **0 ONNX Runtime binary downloads**.
- **Release workflow**: [`.github/workflows/release.yml`](file:///D:/herd/alr/.github/workflows/release.yml) defines multi-platform release builds (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`, `aarch64-apple-darwin`), format/clippy/test gates, `--no-default-features` check, `cargo-audit`, SBOM cargo-metadata dump, build metadata JSON (confirming ONNX weights are not bundled), and `SHA256SUMS.txt`.
- **Reconciled V3–V4 Documentation Inconsistencies (§24)**:
  1. **Choice Log Loss (`6.91` V3 vs `2.06` V4)**: In V3, `JevTypedJudgeEngine::evaluate_choice` rounded exported `probabilities` to 2 decimal places (`(p * 100.0).round() / 100.0`), clamping probabilities `< 0.005` to `0.0` (which `log_loss` floored at `1e-15` -> `-ln(1e-15) = 34.54` across `85/485` checks). V4 `v4_choice.rs` computed unrounded `f64` softmax from `choice_scores` (`2.06`). Documented as a metric-formula change rather than classifier accuracy gain.
  2. **Noul Coverage (`77.9%` V3 `324/416` vs `76.2%` V4 `317/416`)**: V4 `examples/v4_noul.rs` omitted `proposition` and `criteria` fields when rebuilding requests, dropping coverage on `7` checks. Reproduced in V5 `v5_noul_assin2.rs` (`475/615 = 77.2%` full vs `468/615 = 76.1%` dropped).
  3. **Workspace & `sealed_final` Status**: Updated [`README.md`](file:///D:/herd/alr/README.md) crate count from `22` to `23` and updated [`v4-independent-evaluation.md`](file:///D:/herd/alr/docs/reports/v4-independent-evaluation.md) and [`EVOLUTION_TRACKER.md`](file:///D:/herd/alr/docs/EVOLUTION_TRACKER.md) to explicitly record `kit-jev-v2` `sealed_final` as **spent**.
