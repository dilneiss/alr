# V8 — Massive Knowledge Index (Track C, §11–§15)

**Source revision:** `72aeaf9fdc783e4de5079fa46bb5699bf07a186f`
**Worktree snapshot:** `72aeaf9fdc78-447935f3512b0219b430bb50`
**Evidence:** [data/audit/v8/v8-massive-index.json](../../data/audit/v8/v8-massive-index.json) (final), plus two budget ablations (`v8-massive-index-div64-512.json`, `v8-massive-index-div16-512.json`)
**Code:** `crates/alr-models/src/compiled_store.rs` (Massive Skill Index V2), `crates/alr-models/examples/v8_massive_index.rs`
**Tests:** `compiled_store::v8_retrieval_tests` (4 tests: exhaustive parity, high-fanout fallback, revocation, small-bank passthrough)

---

## 1. What the V7 index actually costs

V7 introduced `CompiledDomainIndex`: a term-major CSR posting index with a thread-local accumulator. Its per-query cost is exactly

```text
O( Σ_{t ∈ query ∩ vocab} fanout(t) )   +   O(touched skills × evidence bookkeeping)
```

At 1,000 skills V7 measured 263.5 µs. Profiling the two terms separately in V8 shows which one dominates:

* **Posting traversal** is cheap: the all-shared worst case performs 8,000 posting accumulations at 1,000 skills and costs **144.5 µs**, i.e. ~18 ns per accumulation.
* **Evidence bookkeeping** is not cheap: the V7 path clones an intent `String` and inserts into a per-query `BTreeMap` for **every touched skill** (`competing.insert(intent.clone(), conf)`), then clones again on every top-2 improvement.

The decisive experiment is `synthetic_all_shared`, where every skill has the identical prototype so no pruning method can reduce the work: the exhaustive path needs 144.5 µs / 1,849.5 µs / 22,576.4 µs at 1K / 10K / 100K skills, while V8 needs **20.7 / 186.2 / 1,954.5 µs** — 7.0x / 9.9x / 11.6x on a workload where retrieval cannot help at all. The only difference is that V8 keeps a bounded top-8 evidence set instead of per-skill `String`+`BTreeMap` churn.

This refines V7's own bottleneck #1: high-fanout cost is not primarily CSR traversal, it is **allocation churn per touched skill**.

---

## 2. Massive Skill Index V2

Two stages, with the approximate part isolated and the exact part provably exact:

```text
query
  │  shared feature extraction (identical to V7: masking, prefix features, L2)
  ▼
stage 1 — candidate generation
  │  query terms sorted by ascending fanout (most selective first)
  │  postings visited under a bounded budget B(n) = (96 + n/16).clamp(128, 8192)
  │  each posting list is impact-ordered (weight desc, skill asc)
  ▼
stage 2 — exact rerank
  │  skill-major merge join per candidate (term ids ascending)
  │  every negative prototype of every candidate is evaluated
  │  every revoked/!active skill is absent from the index entirely
  ▼
decision + a sound bound for the skills stage 1 never saw
```

**The sound unseen bound (§12 "never silently skip a safety check").** Stage 1 may skip whole terms. A skill missing from the candidate set contributes *nothing* to any considered term, so its positive score is bounded by the skipped terms alone:

```text
ub_cos  = Σ_{t skipped} qw_t · max_weight(t)      (term_max_weight precomputed per term)
ub_cov  = Σ_{t skipped} qw_t / total_q
ub_pos  = 0.55·clamp(ub_cos) + 0.45·clamp(ub_cov)
second_conf = max(second_conf_over_candidates, ub_pos)
```

Because `conf = pos − 0.5·neg ≤ pos`, `ub_pos` also bounds confidence. This is what prevents the obvious failure mode of retrieval: with one candidate, the margin test would otherwise become infinitely permissive and coverage would silently inflate. The bound makes the margin test **conservative instead of optimistic** — the only direction that is safe for an advisory decision engine.

**Fallbacks that are never skipped**

| Condition | Behaviour |
|---|---|
| candidate set empty | exhaustive evaluation of every skill |
| any query term with `total_q ≈ 0` | deterministic zero-score path, identical to V7 |
| skill revoked / not `active` | never enters `MassiveProtoIndex::build` |
| student-distilled bank (mixed) | V7 group-scan path retained; V2 does not engage |
| bank < 512 prototype skills | `RetrievalMode::ExactScan` (V7 behaviour) |

**Why 512.** At 227 real classes the exhaustive scan costs 21.2 µs and retrieval **loses 13.6 pp of parity** (91.5% at 100, 86.4% at 227 in the pre-tuning run) because it abstains more. Retrieval only pays when the exhaustive scan is expensive, so `MASSIVE_INDEX_MIN_SKILLS = 512`. `RetrievalMode::MassiveApproximate` remains available for operators who explicitly accept the trade-off, and `RetrievalMode::build_with_retrieval` exists so differential tests can force either mode.

---

## 3. Measured results (final artifact)

Hardware: Windows `x86_64`, 20 logical CPUs, `rustc 1.98.1`, release profile (`opt-level=3`, `lto=true`, `codegen-units=1`).
Command:

```bash
cargo run -p alr-models --release --locked --example v8_massive_index \
  -- --out data/audit/v8/v8-massive-index.json
```

### 3.1 Real dataset classes (`real_intents`, 227 Banking77+CLINT150 dev classes, 2,907 validation queries)

| Skills | mode | exact p50 | V8 p50 | parity | accuracy (exact / V8) | coverage |
|---:|---|---:|---:|---:|---|---|
| 7 | exhaustive | 3.0 µs | 2.8 µs | 1.000 | 0.7634 / 0.7634 | 0.8168 |
| 25 | exhaustive | 5.4 µs | 5.4 µs | 1.000 | 0.5000 / 0.5000 | 0.6659 |
| 100 | exhaustive | 12.3 µs | 12.6 µs | 1.000 | 0.3335 / 0.3335 | 0.5217 |
| 200 | exhaustive | 19.5 µs | 19.9 µs | 1.000 | 0.3443 / 0.3443 | 0.5283 |
| 227 | exhaustive | 21.2 µs | 21.1 µs | 1.000 | 0.3402 / 0.3402 | 0.5318 |

**Read this honestly:** the accuracy column is *not* comparable to V7's 93.9% seven-skill suite. These prototypes are compiled here from only 4 examples per class, so absolute accuracy is weak by construction; the purpose of this family is **parity and cost at real vocabulary**, not accuracy. Parity is 1.000 at every tier because no tier reaches the 512-skill retrieval threshold.

### 3.2 Unique-token synthetic family (`synthetic_unique`, faithful re-implementation of the V7 template)

| Skills | exact p50 | V8 p50 | speedup | parity | candidate recall | index RAM |
|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 167.2 µs | **7.5 µs** | 22.3x | 1.000 | 1.000 | 0.5 MiB |
| 2,500 | 429.9 µs | **13.5 µs** | 31.8x | 1.000 | 1.000 | 1.2 MiB |
| 5,000 | 956.0 µs | **22.1 µs** | 43.3x | 1.000 | 1.000 | 2.4 MiB |
| 10,000 | 1,936.1 µs | **2.8 µs** | 691x | 1.000 | 1.000 | 4.9 MiB |
| 25,000 | 5,315.6 µs | **2.2 µs** | 2,416x | 1.000 | 1.000 | 11.7 MiB |
| 100,000 | 24,443.7 µs | **2.9 µs** | 8,429x | 1.000 | 1.000 | 42.8 MiB |

The 10K+ rows are dominated by the rare code token (fanout 1), which is exactly the case dense retrieval was built for. **This family is favourable and is labelled as such.**

### 3.3 Shared-vocabulary family (`synthetic_shared`, 160-word vocabulary, 6 tokens/skill, 1 negative prototype)

| Skills | exact p50 | V8 p50 | speedup | parity | recall | coverage exact → V8 | false accepts |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 38.6 µs | 16.7 µs | 2.3x | 0.731 | 1.000 | 0.346 → 0.077 | 0 |
| 2,500 | 78.3 µs | 21.7 µs | 3.6x | 0.885 | 1.000 | 0.192 → 0.077 | 0 |
| 5,000 | 168.9 µs | 39.2 µs | 4.3x | 0.852 | 0.714 | 0.259 → 0.111 | 0 |
| 10,000 | 346.9 µs | 72.5 µs | 4.8x | 0.733 | 0.786 | 0.467 → 0.200 | 0 |
| 25,000 | 977.5 µs | 94.3 µs | 10.4x | 0.737 | 0.833 | 0.632 → 0.368 | 0 |
| 100,000 | 4,971.3 µs | 363.2 µs | 13.7x | 0.958 | 0.941 | 0.708 → 0.667 | 0 |

**This is the honest cost of retrieval.** Parity loss here is entirely **abstention**, not misclassification: accuracy among decided queries is 1.000 in both modes and **false accepts are 0 at every tier**. The conservative unseen bound converts "I could not see enough competitors" into "I will not decide", which is the correct direction for an advisory engine but a real coverage cost that a deployment must accept knowingly.

### 3.4 Worst case (`synthetic_all_shared`, every skill identical: retrieval impossible)

| Skills | exact p50 | V8 p50 | speedup | parity |
|---:|---:|---:|---:|---:|
| 1,000 | 144.5 µs | 20.7 µs | 7.0x | 1.000 |
| 10,000 | 1,849.5 µs | 186.2 µs | 9.9x | 1.000 |
| 100,000 | 22,576.4 µs | 1,954.5 µs | 11.6x | 1.000 |

Stage 1 degenerates to "every skill", stage 2 evaluates all of them, and the decision is bit-identical to exhaustive evaluation. The remaining 10x is the bounded-evidence change from §1.

### 3.5 Against the V8 targets

| Target (§14, §50) | Result | Status |
|---|---|---|
| 7 prototype skills ≤ 3 µs | 2.8–3.0 µs | ✅ (borderline) |
| 500 skills ≤ 25 µs | 19.0 µs | ✅ |
| 1,000 skills ≤ 50 µs | 7.5 / 16.7 µs (unique / shared) | ✅ |
| 10,000 skills ≤ 500 µs | 2.8 / 72.5 / 186.2 µs | ✅ |
| 100,000 skills: measured limit | 2.9 / 363.2 / 1,954.5 µs | ✅ measured, no target |
| Decision parity preserved | 1.000 real + unique + worst case; 0.73–0.96 shared | ⚠️ family-dependent |
| No silent skipping of negative/revocation guards | enforced + tested | ✅ |
| Index RAM | 42.8 MiB at 100K (unique), 27.5–37.2 MiB (shared/worst) | ✅ |

**Not comparable to V7's 8.2 / 16.4 / 56.0 / 263.5 µs.** V7's synthetic prototypes contained raw tokens only; V8's include the truncated-token prefix features the production pipeline emits, which changes fanout and makes the exhaustive path *faster* at 1,000 skills (167 µs) than V7's 263.5 µs on a similar family. Comparing the two curves directly would be the same class of error documented in REC-11.

---

## 4. Budget ablation (measured, not assumed)

Two budgets on the same workloads:

| Budget rule | 1K shared p50 | recall@1K | 10K shared p50 | recall@10K | parity@10K |
|---|---:|---:|---:|---:|---:|
| `(64 + n/64).clamp(96, 4096)` | 9.3 µs | 0.714 | 34.1 µs | 0.962 | 0.931 |
| `(96 + n/16).clamp(128, 8192)` | 16.7 µs | 1.000 | 72.5 µs | 0.786 | 0.733 |

The wider budget buys +29 pp candidate recall at 1K for +7 µs, and costs latency at 10K while *losing* parity there (more candidates → more skills competing → tighter margins → more abstention). Both budgets meet every latency target, so the selection was made on recall plus worst-case latency: the shipped rule is `(96 + n/16).clamp(128, 8192)` for banks ≤ 25K, and the 100K tier shows it still lands at 363 µs with 0.94 recall. A hard fanout cap (skip terms whose fanout exceeds a multiple of the budget) is the obvious next refinement; it is **not implemented**, because it needs its own parity measurement.

---

## 5. What is *not* implemented (Track C gaps)

| Item | Status | Note |
|---|---|---|
| WAND / MaxScore / block-max safe pruning of postings | not implemented | The sound bound prunes *skills*, not postings; true posting-level pruning needs per-term block maxima and its own equivalence proof. |
| Impact-ordered postings with early termination | partial | Lists are impact-ordered, but traversal never terminates early. |
| Hierarchical domain partitioning | not implemented | Single flat domain index. |
| Incremental index updates (§15) | **not implemented** | No delta segments, no tombstones, no background compaction. A knowledge change today requires rebuilding the index. Promotion/revocation latency under load is therefore unmeasured, and revocation consistency is only "the rebuilt index no longer contains it". |
| SIMD accumulation | not implemented | |
| Compressed postings | not implemented | Postings are `u32`+`f32`. |
| Concurrency during rebuild | not implemented | |

**Consequence:** §15 (incremental updates) and the "concurrent knowledge updates" workload of §14 are **unmet**, not merely unmeasured.

---

## 6. Reproduction

```bash
# 1. unit tests (parity, fallback, revocation, small-bank passthrough)
cargo test -p alr-models --lib v8_retrieval

# 2. full matrix (writes data/audit/v8/v8-massive-index.json)
cargo run -p alr-models --release --locked --example v8_massive_index \
  -- --out data/audit/v8/v8-massive-index.json

# 3. budget ablations used in §4
#    edit `let posting_budget = ...` in crates/alr-models/src/compiled_store.rs to the
#    alternative rule and re-run (2); the two artifacts are committed in data/audit/v8/
```

Real-family input: `data/datasets/dev_export/{banking77,clinc150}` (development split only). `final_test` and `sealed_final` are **not read** by this benchmark.

## 7. Reproducibility

The complete matrix was executed twice from the same worktree. `v8-massive-index-rerun.json` is the second run:

* every decision parity value is **bit-identical** across all 24 published rows;
* every p50 moved by at most **±6%** (for example 7.5 → 7.4 µs at 1K unique, 363.2 → 363.4 µs at 100K shared, 21.2 → 20.7 µs at 227 real classes);
* no tier changed its `massive_active` state or its quality metrics.

Percentiles are computed by nearest-rank over 4–2,000 samples per tier (fewer samples at the largest exhaustive tiers, where each query costs milliseconds). Tail percentiles at the 100K exhaustive tier are therefore indicative, not precise.
