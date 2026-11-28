# ALR V6 — Production Calibration, Multi-Run Performance, Security & Release Certification

**Report scope:** P2/P3 disjoint stress calibration, 3-run `p50/p95/p99/p99.9` & column-CSR optimization, concurrent knowledge security, Learning Lab V2, live polyglot SDKs, ONNX-free binary, and CycloneDX/SPDX SBOMs  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86` · **Rust:** `1.98.1` (`x86_64` Windows, 20 logical CPUs)  
**Artifacts:**
- [v6-calibration-robustness.json](../../data/audit/v6/v6-calibration-robustness.json) · [v6-performance-certification.json](../../data/audit/v6/v6-performance-certification.json)
- [v6-release-verification.json](../../data/audit/v6/v6-release-verification.json) · [v6-polyglot-verification.json](../../data/audit/v6/v6-polyglot-verification.json)
- [alr-v6.cdx.json](../../data/audit/v6/release/alr-v6.cdx.json) · [alr-v6.spdx.json](../../data/audit/v6/release/alr-v6.spdx.json)

---

## 1. Disjoint Calibration Stability Across Stress Regimes

To prevent selection leakage, calibration used strictly disjoint splits: **`cal_fit` (`732` B77 / `750` CLINC)** -> **`cal_select` (`732` / `750`)** -> four held-out validation stress regimes (`clean_val`, `compressed_int8_model`, `imbalanced_5x_shift`, `val_with_oos_contamination`). Notice that scalar `platt`, `isotonic`, and `beta` misfire severely when applied to high-dimensional 77/150-class logits (`ECE 0.25–0.87`), whereas **`multiclass_temp`** is selected consistently on `cal_select` and cuts ECE cleanly while maintaining **`invariant_rank_changes = 0`** and **`action_authorized_always_false = true`**:

| Dataset (`Selected` on `cal_select`) | Validation Stress Regime | N | Raw Top ECE -> Cal ECE | Raw MC NLL -> Cal NLL | Raw MC Brier -> Cal Brier | Top-1 Rank Changes | `action_authorized` Always `false` |
|---|---|---:|---:|---:|---:|---:|---|
| **Banking77** (`multiclass_temp`: `cal_select` `0.0430` ECE / `0.442` NLL) | `clean_val` | 1,572 | `0.3017` -> **`0.0099`** | `0.702` -> **`0.337`** | `0.2552` -> **`0.1345`** | **0** | Yes |
| | `compressed_int8_model` | 1,572 | `0.3120` -> **`0.0204`** | `0.875` -> **`0.493`** | `0.3267` -> **`0.2037`** | **0** | Yes |
| | `imbalanced_5x_shift` | 932 | `0.2948` -> **`0.0102`** | `0.701` -> **`0.348`** | `0.2541` -> **`0.1404`** | **0** | Yes |
| | `val_with_oos_contamination` | 1,572 | `0.3017` -> **`0.0099`** | `0.702` -> **`0.337`** | `0.2552` -> **`0.1345`** | **0** | Yes |
| **CLINC150** (`multiclass_temp`: `cal_select` `0.0241` ECE / `0.313` NLL) | `clean_val` | 1,500 | `0.2811` -> **`0.0125`** | `0.574` -> **`0.221`** | `0.2028` -> **`0.0844`** | **0** | Yes |
| | `compressed_int8_model` | 1,500 | `0.2669` -> **`0.0104`** | `0.591` -> **`0.257`** | `0.2031` -> **`0.1019`** | **0** | Yes |
| | `imbalanced_5x_shift` | 900 | `0.2750` -> **`0.0148`** | `0.588` -> **`0.253`** | `0.1982` -> **`0.0914`** | **0** | Yes |
| | `val_with_oos_contamination` | 1,550 | `0.2681` -> **`0.0135`** | `1.224` -> **`0.883`** | `0.2226` -> **`0.1232`** | **0** | Yes |

> [!IMPORTANT]
> For multi-class serving paths, `multiclass_temp` preserves exact argmax class ranking (`0` changes across `11,098` total scored instances) and keeps confidence strictly advisory (`action_authorized` unconditionally `false`).

---

## 2. Multi-Run Performance Certification & Multi-Skill Root-Cause Fix

All measurements in [v6-performance-certification.json](../../data/audit/v6/v6-performance-certification.json) aggregate **3 independent runs** reporting **median** `p50 / p95 / p99 / p99.9` and throughput.

### 2.1 Single-Model Sparse Serving (`3` Runs Each)

| Model Variant | Queries / Run | Per-Run p50 (`µs`) | Median p50 | Median p95 | Median p99 | Median p99.9 | Median QPS |
|---|---:|---|---:|---:|---:|---:|---:|
| `banking77_sparse_f32` | 1,572 | `[52, 50, 50]` | **50 µs** | 149 µs | 241 µs | 354 µs | **15,155 req/s** |
| `banking77_compressed_f16` | 1,572 | `[59, 58, 61]` | **59 µs** | 171 µs | 268 µs | 402 µs | **13,052 req/s** |
| `banking77_compressed_i8` | 1,572 | `[48, 48, 47]` | **48 µs** | **130 µs** | **196 µs** | **310 µs** | **16,712 req/s** |
| `clinc150_sparse_f32` | 1,500 | `[69, 68, 67]` | **68 µs** | **139 µs** | **217 µs** | **334 µs** | **12,910 req/s** |
| `clinc150_compressed_i8` | 1,500 | `[74, 69, 68]` | **69 µs** | 146 µs | 220 µs | 416 µs | **12,676 req/s** |

### 2.2 Multi-Skill 7-Head Latency Investigation (`n = 148` Queries x `3` Runs)

| Execution Engine Architecture | Per-Run p50 (`µs`) | Median p50 | Median p95 | Median p99 | Median p99.9 | Median QPS |
|---|---|---:|---:|---:|---:|---:|
| `independent_persisted_7skills` (V5 pattern) | `[221, 216, 193]` | 216 µs | 615 µs | 943 µs | 964 µs | 3,781 req/s |
| `shared_features_row_scan` (`SharedFeaturesSkillBank`) | `[86, 88, 108]` | 88 µs | 204 µs | 302 µs | 317 µs | 9,430 req/s |
| **`indexed_shared_column_csr` (`IndexedSharedSkillBank`)** | `[36, 40, 30]` | **36 µs** | **109 µs** | **144 µs** | **174 µs** | **21,367 req/s** |

- **Root cause identified & solved without relaxing artifact checksums:** `MultiSkillExecutor` re-ran `SparseVectorizer` tokenization and `BTreeMap` construction 7 times (`7 x ~45 µs`), while `SharedFeaturesSkillBank::evaluate` linearly scanned `8 x ~15k` per-head tuples (`88 µs`). Compiling active verified immutable heads once into `IndexedSharedSkillBank` column-major CSR reduces 7-head dispatch to **$O(\text{nnz}_{\text{query}})$** and achieves **36 µs median p50 (`6.0x` speedup over V5 multi-skill, `5.65x` throughput gain to `21,367 req/s`)** — even faster than standalone sparse models!

---

## 3. Concurrent Persistence, Crash Recovery & HTTP Security Certification

Executed in [v6_security_certification_tests.rs](../../tests/v6_security_certification_tests.rs):

| Test Case | Verified Guarantee |
|---|---|
| `concurrent_readers_survive_promotion_rollback_and_revocation` | Multi-threaded readers never observe torn snapshots or panics during concurrent promotion, rollback, and immediate skill revocation (`revoked` head immediately blocked) |
| `crash_recovery_ignores_partial_tmp_and_corrupt_checksum` | Crashed `.part` temporary write artifacts and corrupted checksum indices fail safely closed without losing the active verified snapshot |
| `stale_calibration_tampered_artifact_shell_smuggling_and_oversized_payload_blocked` | Mismatched calibration SHA-256 degrades cleanly; altered artifact bytes fail integrity check; shell smuggling attempts never flip `action_authorized` (`false`); >2 MB payload rejected cleanly |
| `http_payload_size_rate_limit_and_timeout_resilience` | Live Playground HTTP server enforces `413 Payload Too Large`, `429 Too Many Requests`, and timeout cancellation cleanly under burst traffic |

---

## 4. Learning Lab V2 & Live Polyglot SDK Verification

- **Learning Lab V2** ([learning_lab.rs](../../crates/alr-cli/src/learning_lab.rs), verified in [v5_learning_lab_tests.rs](../../tests/v5_learning_lab_tests.rs)): Extended with `/api/v1/learning-lab/inspect`, live KPI resource telemetry, knowledge lifecycle timeline, Open-World OOD probe panel, and `SparseInt8` binary inspection — **strictly bound to runtime telemetry (`0` fabricated metrics, zero private training/eval label exposure)**.
- **Live polyglot verification** ([verify_polyglot_sdks.py](../../scripts/verify_polyglot_sdks.py) against live loopback **minimal ONNX-free** `alr playground` + `alr mcp`, [v6-polyglot-verification.json](../../data/audit/v6/v6-polyglot-verification.json)):
  - `python_rest_ok = true` · `python_mcp_ok = true` ([examples/integrations/python/client.py](../../examples/integrations/python/client.py))
  - `php_client_ok = true` · `laravel_service_ok = true` ([AlrDecisionService.php](../../examples/integrations/php/AlrDecisionService.php) & [client.php](../../examples/integrations/php/client.php))
  - `typescript_rest_and_mcp_ok = true` ([examples/integrations/typescript/client.ts](../../examples/integrations/typescript/client.ts))
  - `rust_cli_decide_ok = true` ([examples/integrations/rust/client.rs](../../examples/integrations/rust/client.rs))

---

## 5. Minimal ONNX-Free Release Build, SBOMs & Honest Gaps

Verified by [generate_sbom_and_verify_release.py](../../scripts/generate_sbom_and_verify_release.py) -> [v6-release-verification.json](../../data/audit/v6/v6-release-verification.json):

| Verification Item | Measured Result |
|---|---|
| Minimal build (`cargo build --release --locked -p alr-cli --bin alr --no-default-features`) | **24,521,216 bytes (`23.39 MB`)**, SHA-256 `dce39f06600b9e3cbcb3f6d3cf88a5665793d3ceda2f82bb391e75c06461e142` |
| Minimal dependency graph (`cargo tree -p alr-cli --no-default-features -e normal`) | **`minimal_tree_onnx_deps = []`** (`ort`, `ort-sys`, `tokenizers`, `ndarray` genuinely **absent**) |
| SBOM generation (CycloneDX 1.5 + SPDX 2.3) | **391 crates** cataloged in [alr-v6.cdx.json](../../data/audit/v6/release/alr-v6.cdx.json) and [alr-v6.spdx.json](../../data/audit/v6/release/alr-v6.spdx.json) |
| Workspace test gate (`cargo test --workspace --no-fail-fast`) | **657 passed, 0 failed, 1 ignored** (strict `clippy -D warnings` + `cargo fmt --check` clean) |
| Lifecycle smoke tests | `decide_offline_ok = true` · `upgrade_rollback_verified = true` · `uninstall_clean = true` |

### Unverified / Platform Blockers Disclosed Honestly

1. **Cross-platform native execution:** Only **Windows `x86_64`** was built and executed locally. **Linux `x86_64`, Linux `ARM64`, and macOS `ARM64`** are configured in [ci.yml](../../.github/workflows/ci.yml) and [release.yml](../../.github/workflows/release.yml) but remain **CI/release-runner pending**, not executed in this Windows environment.
2. **Dependency vulnerability & license scanners (`cargo-audit` / `cargo-deny`):** Neither CLI tool is installed on this host, so automated RustSec advisory auditing did not run locally (`release.yml` includes the CI step).
3. **Docker image build & daemon execution:** The updated `--no-default-features` multi-stage [Dockerfile](../../Dockerfile) was authored cleanly, while Docker container build/run was not executed on this machine.
