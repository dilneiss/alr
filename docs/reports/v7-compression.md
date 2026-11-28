# ALR V7 Report — Knowledge Compression & Memory-Bounded Retention (P2.2)

- **Artifact source:** `data/audit/v7/v7-compression.json`
- **Implementation:** `crates/alr-models/src/compression_v2.rs` (`CompressedSparseV2`, `ALRCS2` binary v3 + trailing SHA-256), `crates/alr-cli/examples/v7_p2_learning_and_compression.rs`
- **Unit verification:** `cargo test -p alr-models --lib` (`79 passed; 0 failed`, including `alrcs2_roundtrip_dense_int8_int4_and_tamper_detection`)
- **Command:** `cargo run -p alr-cli --release --features onnx --example v7_p2_learning_and_compression -- --only-compression --out data/audit/v7/v7-compression.json`

---

## 1. Architecture Summary (`ALRCS2` / `CompressedSparseV2`)

V7 introduces `CompressedSparseV2` (`ALRCS2` binary v3 format with trailing SHA-256 integrity verification) to eliminate the two primary sources of footprint and latency overhead in V6 lossless sparse storage:

1. **Vocabulary & lookup layout:** Replaced per-token `String` / `BTreeMap<String, usize>` heap nodes with a contiguous single-allocation `vocab_blob` + `vocab_offsets` table indexed via 32-bit FNV-1a open addressing (`u32` hash + `u32` slot), avoiding per-query allocations.
2. **Margin-weighted feature pruning & quantization:** Scores vocabulary dimensions by discrimination margin and packs retained weights into row-wise quantized representations (`DenseRowInt8`, `DenseRowInt4`, `SparseCscInt8`) with explicit `MemoryBreakdown` byte accounting and process-level RSS measurement (`process_peak_rss_bytes()`).

Tampered bytes in `ALRCS2` payloads fail SHA-256 validation on load and are explicitly rejected (`alrcs2_roundtrip_dense_int8_int4_and_tamper_detection`).

---

## 2. Pareto Benchmarks: Banking77 & CLINC150

Unit conventions: both binary (`MiB`, `1024^2`) and decimal (`MB`, `10^6`) values are reported where measured alongside raw bytes.

### 2.1 Banking77 (`14.98 MB` disk / `15.72 MB` RAM V6 lossless baseline)

| Profile | Val Accuracy | RAM Footprint | Disk Footprint | p50 Latency | p95 Latency | Load Time |
|---|---:|---:|---:|---:|---:|---:|
| `v6_lossless` baseline | — | `15.72 MB` | `14.98 MB` | — | — | — |
| `v7_dense_i8_90pct_lte5mib` | **88.55%** | `3,249,796 B` (`3.10 MiB` / `3.25 MB`) | `2,724,144 B` (`2.60 MiB`) | `22 µs` | `52 µs` | `2.10 ms` |
| `v7_dense_i8_70pct_sub3mib` | 87.21% | `2,377,972 B` (`2.27 MiB` / `2.38 MB`) | `2,114,464 B` (`2.02 MiB`) | `21 µs` | — | — |
| `v7_dense_i4_95pct_sub2mib` | **88.36%** | `2,294,822 B` (`2.19 MiB` / `2.29 MB`) | `1,769,174 B` (`1.69 MiB`) | `24 µs` | — | `1.45 ms` |
| `v7_dense_i4_60pct_sub1_2mib` | 86.77% | `1,375,208 B` (`1.31 MiB` / `1.38 MB`) | `1,111,704 B` (`1.06 MiB`) | `21 µs` | — | `0.86 ms` |

Key results:
- **<= 5 MiB Pareto target met:** `v7_dense_i8_90pct_lte5mib` reaches **88.55%** in `3.10 MiB` RAM / `2.60 MiB` disk (~4.8x RAM reduction vs V6 lossless) at `22 µs` p50 (`2.10 ms` cold load).
- **Sub-2 MiB disk Pareto:** `v7_dense_i4_95pct_sub2mib` retains **88.36%** accuracy in `1.69 MiB` disk / `2.19 MiB` RAM (`24 µs` p50).

### 2.2 CLINC150 (`54.98 MB` disk / `56.41 MB` RAM V6 lossless baseline)

| Profile | Val Accuracy | RAM Footprint | Disk Footprint | p50 Latency | p95 Latency | Load Time | Raw ID-only OOS FAR@0.65 |
|---|---:|---:|---:|---:|---:|---:|---:|
| `v6_lossless` baseline | — | `56.41 MB` | `54.98 MB` | — | — | — | — |
| `v7_dense_i8_70pct_lte8mib` | 90.53% | `7,635,899 B` (`7.28 MiB` / `7.64 MB`) | `7,108,714 B` (`6.78 MiB`) | `31 µs` | `47 µs` | `4.76 ms` | `0.50` |
| `v7_dense_i4_85pct_sub5mib` | **90.60%** | `5,899,771 B` (`5.63 MiB` / `5.90 MB`) | `4,848,302 B` (`4.62 MiB`) | `35 µs` | — | `3.47 ms` | `0.44` |
| `v7_dense_i4_60pct_sub4mib` | 89.33% | `3,934,904 B` (`3.75 MiB` / `3.93 MB`) | `3,407,723 B` (`3.25 MiB`) | `32 µs` | — | — | — |
| `v7_dense_i4_35pct_sub2_2mib` | 83.13% | `2,253,327 B` (`2.15 MiB` / `2.25 MB`) | `1,988,290 B` (`1.90 MiB`) | `28 µs` | — | — | — |

Key results:
- **<= 8 MiB Pareto target met:** `v7_dense_i8_70pct_lte8mib` achieves **90.53%** in `7.28 MiB` RAM / `6.78 MiB` disk (~7.4x RAM reduction vs V6 lossless) at `31 µs` p50 (`47 µs` p95).
- **Int4 compression frontier:** `v7_dense_i4_85pct_sub5mib` achieves **90.60%** in `4.62 MiB` disk / `5.63 MiB` RAM (`35 µs` p50).
- **Honest open-world note on compressed ID-only softmax:** When running `CompressedSparseV2` raw ID-only softmax confidence at `0.65` without the OW-V3 background rejection head (`BG_LABEL` / negative logit shaping documented in [v7-open-world.md](v7-open-world.md)), raw `oos_far@0.65` is high (`0.44`–`0.50`). Open-world OOD gating in production must keep the OW-V3 rejection scoring path rather than relying on bare ID-only softmax thresholding.

---

## 3. Strict Memory-Bounded Continual Retention (`64 KiB` – `64 MiB`)

Every budget tier enforced strict byte accounting (`within_budget = true` across all runs; measured process `peak_rss_bytes = 553,963,520`).

| Memory Budget | `1_fifo` Acc (Footprint / Forget) | `5_class_balanced` Acc (Footprint / Forget) | `7_v7_ewc` Acc (Footprint / Forget) | Budget Compliance |
|---|---:|---:|---:|---|
| `64 KiB` | 2.00% (`46,726 B`) | 0.67% (`47,907 B`) | 1.13% (`47,923 B`) | `within_budget=true` |
| `256 KiB` | 4.47% (`252,999 B`) | 0.73% (`167,512 B`) | 6.27% (`167,649 B`) | `within_budget=true` |
| `1 MiB` | 24.27% (`848,104 B`, `85.25%` forget) | **81.27%** (`939,447 B`, `6.00%` forget) | 77.93% (`941,676 B`, `13.33%` forget) | `within_budget=true` |
| `4 MiB` | 87.40% (`3.66 MiB`, `4.75%` forget) | 88.93% (`3.70 MiB`, `2.67%` forget) | **89.47%** (`3.72 MiB`, **`2.67%` forget**) | `within_budget=true` |
| `16 MiB` | **91.33%** (`11.88 MiB`, `0.92%` forget) | **91.33%** (`11.88 MiB`, `0.92%` forget) | 90.20% (`11.88 MiB`, `2.08%` forget) | `within_budget=true` |
| `64 MiB` | 91.33% (`11.88 MiB`, `0.92%` forget) | 91.33% (`11.88 MiB`, `0.92%` forget) | 90.20% (`11.88 MiB`, `2.08%` forget) | `within_budget=true` |

Takeaways:
1. At extreme sub-MiB limits (`64 KiB` / `256 KiB`), replay + classifier capacity cannot cover multi-task class diversity regardless of policy (honest capacity wall at `< 1 MiB` for 150-class benchmarks).
2. At **`1 MiB`**, FIFO catastrophically forgets (`85.25%` forgetting, `24.27%` accuracy), whereas `5_class_balanced` reaches **81.27%** (`6.00%` forgetting) and `7_v7_ewc` reaches **77.93%** (`13.33%` forgetting) inside `939–942 KiB`.
3. At **`4 MiB`**, `7_v7_ewc` achieves the best accuracy/retention balance (**89.47%** final accuracy, **`2.67%` forgetting**, `3.72 MiB`).
4. At **`16 MiB`** and **`64 MiB`**, total active model + replay state plateaus cleanly at **`11.88 MiB`** (`<= 16 MiB` and `<= 64 MiB`), reaching **91.33%** (`0.92%` forgetting).
