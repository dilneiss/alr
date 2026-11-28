# ALR V7 Report — Hot-Path Profiling, Zero-Allocation Indexing & Skill Scaling (P3.1)

- **Artifact source:** `data/audit/v7/v7-performance.json`
- **Core implementations:**
  - `CompiledDomainIndex` (`crates/alr-models/src/compiled_store.rs`) wired into `ConcurrentSkillRegistry` (`crates/alr-models/src/continuous_learning.rs`)
  - Allocation-free `DecisionCacheEpoch` + `[u8; 32]` SHA-256 keyed `VersionedDecisionCache` (`crates/alr-models/src/cache_policy.rs`, `crates/alr-models/src/decision_runtime.rs`)
  - Cached service instances in `alr-mcp` (`crates/alr-mcp/src/server.rs`) and hot-path disk log removal in `playground_server.rs`
- **Command:** `cargo run -p alr-cli --release --features onnx --example v7_p3_perf_and_concurrency`

---

## 1. Optimization Root Causes & Changes Implemented

Profiling the V6 hot paths exposed five avoidable per-request costs:
1. **N-times re-tokenization & heap maps (`MultiSkillExecutor::evaluate_loaded`):** Calling `score_compiled_skill(skill, text)` inside a loop over `N` skills invoked `mask_entities(text)`, `tokenize(...)`, and `BTreeMap<String, f32>` allocations `N` times per request (plus constructing fresh prototype `BTreeMap`s for every positive/negative prototype on every call).
2. **Duplicate multi-class student evaluations:** `CompiledSkill` entries sharing an identical `SparseLinearClassifier` re-executed TF-IDF extraction and full softmax `N` times.
3. **Epoch cloning & heap SHA-256 hex formatting (`UnifiedDecisionService::get_or_compute_envelope` / `DecisionCacheEpoch`):** Cloning 8 `String`s and a `BTreeSet` plus heap-allocating 64-byte hex key strings occurred on every single cache lookup.
4. **Synchronous per-request disk I/O (`playground_server::professor_remoto`):** When `ALR_TEACHER_URL` was unset, `teacher_log(...)` opened and appended `alr-teacher.log` on every `/api/v1/decisions` request.
5. **Per-call `8 MiB` cache construction (`alr-mcp::server::execute_tool` `alr.decide`):** Rebuilt `CalibrationRuntime::from_env` + `UnifiedDecisionService` (`VersionedDecisionCache`) + `SystemOneEngine` on every JSON-RPC call.

**V7 Solution (`CompiledDomainIndex` + cache/transport optimizations):**
- Built `CompiledDomainIndex` once per snapshot swap in `ConcurrentSkillRegistry`:
  - Contiguous byte-packed vocabulary (`DomainVocabIndex`) with 32-bit FNV-1a open-address lookup (0 allocations per lookup).
  - Column-major inverted CSR posting tables (`pos_head`/`pos_skill`/`pos_weight`, `neg_head`/`neg_proto`/`neg_weight`) paired with `thread_local!` stamped sparse accumulators (`DomainEvalScratch`) so untouched skills pay 0 compute and 0 memory zeroing.
  - Deduplicated `IndexedSparseStudent` groups evaluated once per unique student without allocating `BTreeMap` probability maps internally.
- Zero-alloc stack `[u8; 64]` / `[u8; 32]` keys in `DecisionCacheEpoch` & `VersionedDecisionCache`.
- Static `OnceLock` service/engine reuse in `alr-mcp` and skip-on-unset `ALR_TEACHER_URL` in `playground_server.rs`.

Unit parity test `compiled_domain_index_matches_baseline_across_prototype_and_student_skills` verifies exact score/decision agreement against `MultiSkillExecutor::evaluate_loaded_baseline`.

---

## 2. BEFORE vs AFTER: 7-Skill Active Banking77 Domain (`4,440` Held-Out Evaluations)

Targets: `p50 <= 25 µs`, `p95 <= 80 µs`, `p99 <= 120 µs`, throughput `>= 30,000 req/s`.

| Evaluator | RAM | p50 | p95 | p99 | Mean | Throughput | Overall / Selective Acc | Target Status |
|---|---:|---:|---:|---:|---:|---:|---:|---|
| `v6_prototype_linear` (before) | `11,976 B` | `158.9 µs` | `243.9 µs` | `287.6 µs` | `170.03 µs` | `5,879.19 req/s` | 93.92% / 97.89% | Baseline |
| **`v7_compiled_domain_index_proto`** | `21,521 B` | **`3.5 µs`** | **`7.7 µs`** | **`9.3 µs`** | **`4.01 µs`** | **`246,872.39 req/s`** | **93.92% / 97.89%** | **All met (`45.4x` p50)** |
| `v6_student_linear` (before) | `1,490,188 B` | `158.8 µs` | `454.2 µs` | `632.0 µs` | `198.98 µs` | `5,022.17 req/s` | 99.32% / 99.32% | Baseline |
| **`v7_compiled_domain_index_student`** | `400,163 B` | **`10.7 µs`** | **`27.1 µs`** | **`36.1 µs`** | **`12.78 µs`** | **`77,935.48 req/s`** | **99.32% / 99.32%** | **All met (`14.84x` p50)** |
| `v6_indexed_shared_skill_bank` | `1,754,746 B` | `26.3 µs` | `71.0 µs` | `97.1 µs` | `32.27 µs` | `30,915.80 req/s` | 98.65% / 99.32% | Reference |

Every target for 7-skill evaluation is exceeded with substantial headroom while preserving exact accuracy.

---

## 3. Compiled Skill Scaling Sweep (`1 .. 1,000` Active Skills)

Combined Banking77 + CLINC150 real classes (`227` classes) plus deterministic synthetic enterprise intents up to `1,000` active skills:

| Active Skills | Build Time | Index RAM | V7 `p50` | V7 `p95` | V7 `p99` | V7 Throughput | V6 Linear `p50` | V6 Throughput | Speedup (`p50` / `RPS`) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `1` | `0.05 ms` | `3,685 B` | `2.8 µs` | `5.0 µs` | `6.7 µs` | `331,564.99 req/s` | `13.0 µs` | `73,909.83 req/s` | `4.64x` / `4.49x` |
| `7` | `0.18 ms` | `10,269 B` | `3.3 µs` | `5.8 µs` | `9.3 µs` | `267,193.93 req/s` | `71.9 µs` | `13,712.91 req/s` | `21.79x` / `19.48x` |
| `25` | `0.67 ms` | `31,175 B` | `4.8 µs` | `7.6 µs` | `9.4 µs` | `197,795.24 req/s` | `282.4 µs` | `3,213.85 req/s` | `58.83x` / `61.54x` |
| `100` | `2.60 ms` | `90,998 B` | `8.2 µs` | `17.7 µs` | `22.7 µs` | `102,338.08 req/s` | `1,129.5 µs` | `891.76 req/s` | `137.74x` / `114.76x` |
| `250` | `5.22 ms` | `182,110 B` | `16.4 µs` | `40.4 µs` | `46.1 µs` | `49,602.85 req/s` | `2,589.1 µs` | `387.93 req/s` | `157.87x` / `127.87x` |
| `500` | `9.22 ms` | `319,794 B` | `56.0 µs` | `103.7 µs` | `175.3 µs` | `15,775.98 req/s` | `10,122.0 µs` | `98.89 req/s` | `180.75x` / `159.53x` |
| `1,000` | `35.98 ms` | `594,057 B` | `263.5 µs` | `426.5 µs` | `510.9 µs` | `3,632.93 req/s` | `20,531.0 µs` | `48.87 req/s` | `77.92x` / `74.34x` |

**Honest bottleneck note at `500–1,000` skills:** Synthetic skill templates share generic filler words (`"the"`, `"please"`, `"action"`), increasing inverted posting list fanout at 773+ synthetic classes (`3.3 µs` at 7 skills -> `56.0 µs` at 500 -> `263.5 µs` at 1,000), yet `CompiledDomainIndex` remains **77.92x faster** (`263.5 µs` vs `20.53 ms`) and occupies only **`594,057 B` (`~580 KiB`)** RAM for `1,000` active skills.

---

## 4. JevTypedJudgeEngine, SystemOneEngine, Versioned Cache & E5 ONNX Baseline

| Component / Path | Iterations | p50 | p95 | p99 | Mean | Throughput | Notes |
|---|---:|---:|---:|---:|---:|---:|---|
| `jev_evaluate_headless_unique` | 640 | `40.9 µs` | `88.0 µs` | `191.9 µs` | `48.81 µs` | `20,463.37 req/s` | Multi-question Choice+Noul+Score |
| `systemone_ask_with_service_64_variants` | 640 | `40.7 µs` | `81.5 µs` | `203.2 µs` | `51.52 µs` | `19,391.18 req/s` | Canonical `UnifiedDecisionService` |
| `versioned_decision_cache_warm_hit` | 2,000 | `0.7 µs` | `0.8 µs` | `2.3 µs` | `0.76 µs` | `1,248,439.45 req/s` | `hits=2575, misses=65, approx=43,680 B` |
| `E5OnnxEncoder` (`e5-small`, CPU) | 60 | `12.01 ms` | `42.67 ms` | `79.81 ms` | `17.05 ms` | `58.65 req/s` | Process peak RSS `1,169,784,832 B` (`1,115.6 MiB`) |
