# ALR V6 — Knowledge Compression, Binary Serialization & Safe Multi-Skill Composition

**Report scope:** P1/P2 `ALRCS1` compact binary student representation (`f32 / f16 / int8 + pruning`), load latency, and isolated shared-backbone multi-skill composition  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86` · **Rust:** `1.98.1` (`x86_64` Windows, 20 logical CPUs)  
**Runners & Artifacts:**
- [compression.rs](../../crates/alr-models/src/compression.rs) · [v6_compression_and_composition.rs](../../crates/alr-cli/examples/v6_compression_and_composition.rs)
- [v6-knowledge-compression.json](../../data/audit/v6/v6-knowledge-compression.json) · [v6-knowledge-composition.json](../../data/audit/v6/v6-knowledge-composition.json)

---

## 1. Compact `ALRCS1` Sparse Knowledge Format & Pareto Frontier

V5 persisted compiled students as verbose JSON (`26.30 MB` on Banking77, `97.88 MB` on CLINC150), taking `139 ms`–`525 ms` to parse and allocate. V6 introduces `ALRCS1` ([compression.rs](../../crates/alr-models/src/compression.rs)), supporting:
1. Magnitude/relative threshold pruning (`weight_abs_prune`, `weight_rel_prune`) + vocabulary top-K feature filtering (`vocab_keep_fraction`),
2. Lossless binary `f32`, `f16` (IEEE 754 half-float), and per-feature symmetric `int8` weight quantization,
3. Embedded integrity checksums inside the binary artifact header.

### 1.1 Banking77 Pareto Curve (77 Classes, `n = 1,572` Val)

| Variant | Precision & Vocab Kept | Accuracy | Macro-F1 | Cal ECE | Disk MB (% JSON) | RAM MB | Load ms (Speedup) | Warm p50 / p95 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| *Baseline JSON (`v5_frozen`)* | `f32`, 30,722 (100%) | 90.71% | — | — | `26.30 MB` (100%) | 9.02 MB* | `139.0 ms` (1.0x) | `49 µs` / — |
| `sparse_lossless_binary` | `sparse_f32`, 30,722 | **90.71%** | 0.9068 | 0.0204 | `14.29 MB` (54.3%) | 14.99 MB | `17.4 ms` (8.0x) | `56 µs` / 151 µs |
| **`keep_75pct_f16`** *(Pareto winner)* | `sparse_f16`, 23,042 (75%) | **90.52%** (`-0.19%`) | 0.9045 | 0.0243 | **`7.10 MB` (27.0%)** | 7.62 MB | **`13.9 ms` (10.0x)** | `63 µs` / 191 µs |
| `keep_50pct_i8` | `sparse_int8`, 15,361 (50%) | 85.81% | 0.8576 | 0.0290 | **`3.64 MB` (13.8%)** | 3.99 MB | **`5.2 ms` (26.7x)** | **`43 µs`** / 122 µs |
| `keep_35pct_i8_sub5mb_target` | `sparse_int8`, 10,753 (35%) | 72.14% | 0.7173 | 0.0318 | `2.44 MB` (9.3%) | 2.69 MB | `3.6 ms` | `46 µs` / 129 µs |
| `keep_25pct_i8` *(cliff disclosed)* | `sparse_int8`, 7,681 (25%) | 44.02% | 0.4236 | 0.0148 | `1.63 MB` (6.2%) | 1.80 MB | `2.2 ms` | `33 µs` / 90 µs |
| `keep_10pct_i8` *(cliff disclosed)* | `sparse_int8`, 3,072 (10%) | 12.02% | 0.0847 | 0.0176 | `0.59 MB` (2.3%) | 0.67 MB | `1.0 ms` | `28 µs` / 69 µs |

*\*Baseline JSON reported raw weight tensor slice (`9.02 MB`); compressed structs account total in-memory table + CSR buffers (`14.99 MB` lossless).*

### 1.2 CLINC150 Pareto Curve (150 Classes, `n = 1,500` ID + `50` OOS Val)

| Variant | Precision & Vocab Kept | Accuracy | Macro-F1 | Cal ECE | OOS FAR @0.65 | Disk MB (% JSON) | RAM MB | Load ms (Speedup) | Warm p50 / p95 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| *Baseline JSON (`v5_frozen`)* | `f32`, 59,559 (100%) | 94.67% | — | — | — | `97.88 MB` (100%) | 34.08 MB* | `524.9 ms` (1.0x) | `66 µs` / — |
| `sparse_lossless_binary` | `sparse_f32`, 59,559 | **94.67%** | 0.9462 | 0.0173 | 14.0% | `52.54 MB` (53.7%) | 53.90 MB | `58.1 ms` (9.0x) | `125 µs` / 289 µs |
| **`keep_75pct_f16`** *(Pareto winner)* | `sparse_f16`, 44,669 (75%) | **94.27%** (`-0.40%`) | 0.9419 | **0.0131** | 18.0% | **`25.64 MB` (26.2%)** | 26.66 MB | **`42.9 ms` (12.2x)** | `137 µs` / 313 µs |
| **`keep_50pct_i8`** *(compact sweet spot)* | `sparse_int8`, 29,780 (50%) | **93.13%** (`-1.54%`) | 0.9305 | 0.0148 | 18.0% | **`12.86 MB` (13.1%)** | **13.54 MB** | **`22.5 ms` (23.3x)** | **`110 µs`** / 275 µs |
| `keep_35pct_i8_sub5mb_target` | `sparse_int8`, 20,846 (35%) | **91.07%** | 0.9098 | 0.0135 | 18.0% | `8.60 MB` (8.8%) | 9.08 MB | `12.8 ms` (41.0x) | `110 µs` / 265 µs |
| `keep_25pct_i8` | `sparse_int8`, 14,890 (25%) | 86.53% | 0.8651 | 0.0226 | 20.0% | `5.71 MB` (5.8%) | 6.05 MB | `8.8 ms` | `91 µs` / 223 µs |
| `keep_10pct_i8` | `sparse_int8`, 5,956 (10%) | 61.47% | 0.6154 | 0.0327 | 2.0% | `2.06 MB` (2.1%) | 2.20 MB | `3.7 ms` | `70 µs` / 173 µs |

### Compression Findings

- **`keep_75pct_f16` cuts disk footprint by 73%–74%** (`26.3 MB -> 7.10 MB` on Banking77, `97.9 MB -> 25.64 MB` on CLINC150) and loads **10x–12x faster** at virtually lossless accuracy (`-0.19%` and `-0.40%`).
- **`keep_50pct_i8` cuts disk footprint by 86%–87%** (`13.1%–13.8%` of JSON size) and loads **23x–27x faster** (`5.2 ms` / `22.5 ms`), keeping CLINC150 above `93.1%`! Note that aggressive pruning below 35% vocabulary (`25% / 10%`) hits a steep feature-starvation cliff on fine-grained 77-intent Banking77 (`44.0% / 12.0%`) — so V6 recommends `f16 @ 75%` or `int8 @ 50%` as default profiles.

---

## 2. Multi-Skill Composition & Isolated Revocation

**Artifact:** [v6-knowledge-composition.json](../../data/audit/v6/v6-knowledge-composition.json)

| Architecture (7 Banking77 Skills + OOS/Near-Topic Guards) | Raw ID Acc | Coverage | Near-Topic FAR | OOS FAR | Total RAM / Reload Time | Duplication Ratio |
|---|---:|---:|---:|---:|---:|---:|
| `independent_per_skill_ovr` | **89.77%** | 93.18% | 11.25% | 6.0% | `603,920 B` / — (`fit 1,796 ms`) | 1.0x (disjoint per-skill OVR) |
| **`shared_features_specialized_heads`** | **82.95%** | 85.80% | **4.58%** | **0.0%** | `3,368,205 B` / shared vocabulary | **1.0x** shared vocab |
| `persisted_compiled_store_7_skills` (reloaded from disk) | **80.68%** | 83.52% | **3.22%** | 4.0% | `204.1 ms` cold reload | **7.0x** (un-deduped stores) |

**Revocation & safety certification (directly verified in composition run):**
- `revoked_capability_removed = true`
- `revoked_intent_blocked = true`
- `sibling_accuracy_after_revoke = 82.78%` (disabling a skill immediately isolates its intent head without degrading sibling heads by >`0.18%`)
- `action_authorized_violations = 0`

*(See [v6-production-certification.md](v6-production-certification.md) for the subsequent column-major CSR optimization `IndexedSharedSkillBank` that drops 7-head composition p50 latency from `216 µs -> 88 µs -> 36 µs` at `21,367 req/s`.)*
