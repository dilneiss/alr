# ALR V6 — V5 Baseline Freeze, Independent Evaluation Protocol, and Evidence Comparability

**Report scope:** P0 baseline freeze, maintainer-controlled `final_test` execution protocol, and V5 comparability audit  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86`  
**Frozen V5 baseline snapshot (`scripts/snapshot_id.sh`):** `ce6038369e27-8a694ae915030716510c97cf`  
**Toolchain:** `rustc 1.98.1 (48a229cea 2026-09-01)`  
**Hardware:** `x86_64`, Windows (`20` logical CPUs; host 13th Gen Intel Core i7-13650HX, 63.7 GB RAM)

---

## 1. Executive Summary

Before beginning V6 development, the V5 baseline candidates were frozen on development and validation splits only, hashed into a canonical submission manifest, and audited across closed-world and open-world operating points. No real `final_test` or `sealed_final` label was inspected, tuned on, or executed by the development agent: final external test evaluation remains a maintainer-only single-shot step via `alr final-eval`.

### Dataset Manifests & Provenance

| Dataset | Revision & License | Manifest File | Tracked Upstream File SHA-256 |
| :--- | :--- | :--- | :--- |
| **Banking77** | `57ec275d8078af65b7731c2a98be812d844a6d6b` (`CC-BY-4.0`) | [banking77.json](../../data/datasets/manifests/banking77.json) | `train.csv` `b06e26ac...`, `test.csv` `d12d6e3b...`, `categories.json` `53261da8...` |
| **CLINC150** | `828f8093932c8fe6ca7936c3d2e52903b1c523de` (`CC-BY-3.0`) | [clinc150.json](../../data/datasets/manifests/clinc150.json) | `data_full.json` `36923c37...`, `domains.json` `b947b579...` |
| **ASSIN 2** | `assin2-stil2019-tfds-v1.0.0-sha256-pinned` | [assin2.json](../../data/datasets/manifests/assin2.json) | `train.xml` `0909e113...`, `validation.xml` `b6639e7f...`, `test.xml` `246fbaa0...` |

---

## 2. Reconstructed Frozen V5 Baseline Manifest

Because the original V5 scripts persisted JSON metrics without saving serialized `.artifact.json` weights, the frozen V5 baseline was **deterministically reconstructed** from `dev_export` using original V5 seeds and hyperparameters, and is explicitly labeled `reconstructed_from_v5_protocol` in [v5-baseline-manifest.json](../../models/frozen/v5/v5-baseline-manifest.json) and [submission-manifest.json](../../models/frozen/v5/submission-manifest.json) (`manifest_sha256`: `ee73c03116e6da2937149787a4011a204c87de9936888f796ecc3a6270e29238`, created `2026-11-28T04:02:48Z`).

| Candidate ID | Dataset | Hyperparameters (`seed = 11`) | Student SHA-256 (first 16) | Teacher SHA-256 (first 16) | Calibrator Method & SHA-256 (first 16) | Routing / Cutoff |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `banking77_v5_sparse_kd` | `banking77` | `epochs=45, lr=0.12, c_reg=4.0, bs=128, alpha_soft=0.5, T=1.5` | `9e4b88bb1e12f0db` (`27,575,655 B` disk, `9,462,684 B` RAM) | `608c71af87da39d3` (`E5`) | `platt` `51eb5ddcbdadff64` | Closed-world (`oos_threshold = null`) |
| `clinc150_v5_sparse_kd` | `clinc150` | `epochs=45, lr=0.12, c_reg=4.0, bs=128, alpha_soft=0.5, T=1.5` | `6bb8f254ac7a3ff4` (`102,637,787 B` disk, `35,736,000 B` RAM) | `b48a31fff2acdca1` (`E5`) | `platt` `a346017058f5e5be` | `cal_prob < 0.65` |
| `assin2_v5_sparse_binary` | `assin2` | `epochs=40, lr=0.10, c_reg=4.0, bs=64` | `96684313063ef497` (`2,424,675 B` disk, `379,072 B` RAM) | `None` | `cal.json` `479b489d80709d3b` | Binary cutoff `0.26` |

> [!IMPORTANT]
> Reconstruction disclosure: Because V5 omitted persisted student weight blobs, exact bit-for-bit equality against ephemeral V5 in-memory training runs is inferred from matching deterministic hyperparameters and validation metrics (`90.71%` Banking77, `94.67%` CLINC150, `87.80%` ASSIN 2).

---

## 3. V5 Evidence Comparability Audit

**Runner:** `cargo run -p alr-cli --release --example v6_freeze_v5_and_audit` ([v6_freeze_v5_and_audit.rs](../../crates/alr-cli/examples/v6_freeze_v5_and_audit.rs))  
**Artifact:** [v5-comparability-audit.json](../../data/audit/v6/v5-comparability-audit.json)

The comparability audit reconciles V5 validation accuracy numbers against V5 latency/memory configurations and operating thresholds:

| Dataset | Variant | Val In-Scope N | Val OOS N | Coverage | Raw Agreement | Selective Acc | Macro-F1 | OOS FAR | Cal ECE | Disk Bytes | Weight RAM | Val p50 / Mean |
| :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Banking77** | `sparse_kd_word_and_char` (top-1) | 1,572 | 0 | 100.0% | **90.71%** (1,426/1,572) | 90.71% | 0.9068 | N/A | 0.0193 | 27,575,655 | 9.02 MB | **88 µs** / 111.5 µs (`8,972 req/s` mean) |
| **Banking77** | `sup_hybrid_sparse_masked_v5_perf` | 1,572 | 0 | 100.0% | 89.50% (1,407/1,572) | 89.50% | 0.8971 | N/A | 0.0381 | 43,437,946 | 14.28 MB | 127 µs / 169.4 µs (`5,902 req/s` mean) |
| **CLINC150** | `sparse_kd_word_and_char` (top-1) | 1,500 | 50 | 100.0% | **94.67%** (1,420/1,500) | 94.67% | 0.9462 | **100.0%** (50/50) | 0.0132 | 102,637,787 | 34.08 MB | **109 µs** / 122.2 µs (`8,185 req/s` mean) |
| **CLINC150** | `sparse_kd_word_and_char` (`cal_prob >= 0.65`) | 1,500 | 50 | 94.93% | 91.60% (1,374/1,500) | **96.49%** (1,374/1,424) | 0.9645 | **16.0%** (8/50) | 0.0070 | 102,637,787 | 34.08 MB | 109 µs / 122.2 µs |
| **CLINC150** | `sup_hybrid_sparse_masked_v5_perf` | 1,500 | 50 | 100.0% | 92.00% (1,380/1,500) | 92.00% | 0.9192 | 100.0% | 0.0372 | 103,896,097 | 34.33 MB | 135 µs / 151.0 µs (`6,624 req/s` mean) |
| **ASSIN 2** | `assin2_v5_sparse_binary` (`cutoff=0.26`) | 500 | — | 100.0% | **87.80%** (aff. prec **84.36%**) | 87.80% | — | — | 0.0326 | 2,424,675 | 379,072 B | **374 µs** |

### Key Comparability Findings

1. **Vocabulary difference between V5 perf config and frozen SparseKD student:** `v5-perf-bench` profiled `sup_hybrid_sparse_masked` with 60k/48.6k features (matching `14.28 MB` RAM on Banking77 / `~14.97 MB` headline artifact weight RAM), whereas the higher-accuracy distilled `sparse_kd_word_and_char` model uses 30,722 features on Banking77 (`88 µs p50`) and 59,559 features on CLINC150 (`109 µs p50`, `34.08 MB` RAM). V6 benchmarks report exact `weight_ram_bytes` and `disk_bytes` alongside every row.
2. **Thresholded vs unthresholded CLINC150 comparison:** Without a rejection gate, SparseKD accepts 50/50 OOS queries (`100.0%` FAR) while hitting `94.67%` closed-world ID accuracy. Applying the frozen `cal_prob < 0.65` gate drops OOS FAR to `16.0%` (8/50) and raises selective accuracy to `96.49%`, at `94.93%` coverage (`91.60%` raw ID agreement).
3. **Cache key count discrepancy resolved:** `dev_cache_extra_non_dev_keys` (`77` on Banking77, `150` on CLINC150) comes from synthetic label-description keys seeded during teacher feature warmup alongside `6,967` / `15,000` training examples and `1,464` / `1,500` calibration examples — zero validation or `final_test` rows were leaked into the dev cache.

---

## 4. Maintainer-Controlled Final External Evaluation Protocol

The isolation boundary is enforced both architecturally (`DevDatasetBundle` vs `FinalEvalHandle`) and by regression tests in [v6_final_eval_isolation_tests.rs](../../crates/alr-models/tests/v6_final_eval_isolation_tests.rs).

### Verification Command & Single-Shot Handoff

1. Verify test isolation guards pass (run in CI and locally):
   ```bash
   cargo test -p alr-models --test v6_final_eval_isolation_tests
   ```
2. Maintainer executes single-shot evaluation once ready (never executed by the development agent):
   ```bash
   cargo run -p alr-cli --release -- final-eval --manifest models/frozen/v5/submission-manifest.json --out data/audit/v6/v5-final-eval-maintainer.json
   ```

### Status & Blocker Disclosure

- **Final test status (`final_test` / `sealed_final`):** **Not executed** during V6 development by deliberate isolation policy. Real external generalization metrics on the `3,080` Banking77, `5,500` CLINC150, and `2,448` ASSIN 2 final examples await maintainer execution of the pinned manifest command above.
