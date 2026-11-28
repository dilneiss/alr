# ALR V8 — Final Report

**Mission:** *Learn once. Decide locally.*
**Baseline:** `72aeaf9fdc783e4de5079fa46bb5699bf07a186f` (`main`), worktree snapshot `72aeaf9fdc78-447935f3512b0219b430bb50`
**Toolchain:** `rustc 1.98.1`, Windows `x86_64`, 20 logical CPUs, release profile `opt-level=3 / lto=true / codegen-units=1`
**Tracker:** [docs/V8_EVOLUTION_TRACKER.md](../V8_EVOLUTION_TRACKER.md)

This report is deliberately smaller than the mission it answers. V8 asked for fifteen tracks. **One track was executed end-to-end with measured evidence (Track C, knowledge scaling); one audit track was executed (Track A, evidence reconciliation); the rest are `pending` or `blocked` and say so.** Nothing is described here that does not have an artifact.

---

## 1. What was actually built

### 1.1 Massive Skill Index V2 (`crates/alr-models/src/compiled_store.rs`)

`CompiledDomainIndex` — the object `ConcurrentSkillRegistry` and the CLI learning lab already use — now dispatches per query:

```text
if bank < 512 prototype skills  → V7 exhaustive scan  (unchanged, bit-identical)
else                            → MassiveProtoIndex:
      stage 1  bounded candidate generation: query terms ascending by fanout,
               impact-ordered posting lists, budget B(n) = (96 + n/16).clamp(128, 8192)
      stage 2  exact rerank of candidates: skill-major merge join over term ids,
               every negative prototype of every candidate re-evaluated
      +        sound upper bound on the score of skills stage 1 never visited,
               folded into the margin test so retrieval cannot inflate confidence
```

Enforced invariants (tested): revoked / non-`active` skills never enter the index; negative prototypes are never skipped; empty shortlists fall back to exhaustive evaluation; student-distilled banks keep the V7 group-scan path.

### 1.2 New public surface

| Item | Purpose |
|---|---|
| `RetrievalMode::{Auto, ExactScan, MassiveApproximate}` | auto policy, V7 reproduction, forced retrieval for differential tests |
| `CompiledDomainIndex::build_with_retrieval` | build any policy |
| `CompiledDomainIndex::retrieval_mode` / `massive_index_active` | runtime introspection |
| `RetrievalProbe` + `probe_retrieval` / `skill_index_of` | candidate-set diagnostics for evaluation, not for serving |
| `RetrievalStats` | postings traversed, terms used/skipped, candidates |
| `MASSIVE_INDEX_MIN_SKILLS = 512`, `COMPETING_EVIDENCE_LIMIT = 8` | documented policy constants |

### 1.3 Evidence produced

| Artifact | Content |
|---|---|
| `data/audit/v8/v8-massive-index.json` | 4 workload families × 3–8 tiers: p50/p95/p99, throughput, build time, index RAM, parity, accuracy, coverage, selective accuracy, false accepts, candidate recall, retrieval diagnostics, process peak RSS |
| `data/audit/v8/v8-massive-index-div64-512.json`, `…-div16-512.json` | posting-budget ablation |
| `data/audit/v8/v8-massive-index-rerun.json` | independent re-run of the final matrix (reproducibility) |
| `data/audit/v8/v8-evidence-reconciliation.json` | 12 reconciled V7 claims |
| `data/audit/v8/v8-workspace-tests-full.log` | full workspace test output + exit status |

### 1.4 Reports

`v8-evidence-reconciliation.md`, `v8-massive-knowledge-index.md`, `v8-final-report.md`. The other thirteen report files named in §52 were **not** written, because writing them would mean describing work that does not exist.

---

## 2. Headline measurements

| Workload | Skills | V7-style exhaustive | V8 | Speedup | Parity |
|---|---:|---:|---:|---:|---:|
| Real Banking77+CLINC150 dev classes | 227 | 21.2 µs | 21.1 µs | 1.00x | 1.000 |
| Synthetic unique token | 1,000 | 167.2 µs | **7.5 µs** | 22.3x | 1.000 |
| Synthetic unique token | 10,000 | 1,936.1 µs | **2.8 µs** | 691x | 1.000 |
| Synthetic unique token | 100,000 | 24,443.7 µs | **2.9 µs** | 8,429x | 1.000 |
| Synthetic shared vocabulary | 1,000 | 38.6 µs | 16.7 µs | 2.3x | 0.731 |
| Synthetic shared vocabulary | 100,000 | 4,971.3 µs | 363.2 µs | 13.7x | 0.958 |
| All skills identical (worst case) | 100,000 | 22,576.4 µs | 1,954.5 µs | 11.6x | 1.000 |

Index RAM: 0.5 MiB at 1K → 42.8 MiB at 100K prototype skills. Whole-benchmark process peak RSS: 659 MiB (holds four families up to 100K skills simultaneously).

**The single most useful finding is not the speedup.** It is that V7's "posting fanout" bottleneck was mis-attributed: on the all-shared family, where retrieval is impossible and posting work is identical in both engines, V8 is **11.6x faster at 100K skills purely because it stopped cloning an intent `String` and inserting into a `BTreeMap` for every touched skill**. The dominant cost at high fanout was allocation churn in evidence bookkeeping, not CSR traversal.

---

## 3. Honest negative results

1. **Retrieval costs coverage, not correctness.** On real classes at 100–227 skills, forcing retrieval cut accuracy 34.0% → 27.1% and coverage 53.2% → 39.6% with candidate recall 99.6% — i.e. the loss came entirely from the conservative unseen bound, not from missing the right candidate. Mitigated by only engaging above 512 skills; the trade-off is documented, not hidden.
2. **On a shared-vocabulary bank, parity is 0.73–0.96 and coverage drops up to 4.5x**, while false accepts stay at 0. Abstention, not error — but a real operational cost.
3. **The wider posting budget is not monotonically better**: it raised recall at 1K skills but *lowered* parity at 10K because more candidates produce tighter margins. Budget selection is a genuine Pareto choice, and the ablation is committed rather than hidden.
4. **`synthetic_unique` at 10K–100K is a favourable case** (one fanout-1 token per skill) and is labelled as such; quoting 2.9 µs at 100K without that label would repeat the REC-11 mistake.
5. **`cargo audit` / `cargo deny check` were not executed** (binaries absent). **No soak beyond 12 s**, **no Docker runtime verification**, **no ARM64 build**, **no frozen V7/V8 artifact manifests**, **no independent evaluation handoff**.
6. **The workspace test gate is not green**: 673 passed, **1 failed**, 1 ignored across 121 targets. The failure is a pre-existing wall-clock assertion in a debug-build test (`phase34_jev_and_agentscope_supremacy_tests::test_systemone_api_choice_noul_score`, `< 1000 µs`; observed 1540 µs and 2175 µs, then passing twice on re-run). It does not touch `CompiledDomainIndex`. It is reported as a failure, not waived.

---

## 4. Answers to §56, with evidence

1. **Is ALR significantly lighter than V7?** **Not measured.** No headless binary was built in V8 (Track B pending); the only footprint numbers are V7's (17.13 MiB Linux ELF).
2. **Is it faster under equivalent workloads?** **Yes, on knowledge routing**: 22x–8,429x on selective workloads and 2.3x–13.7x on high-overlap workloads at matched banks and queries, with parity measured against the exhaustive engine on the same index build.
3. **Can it handle thousands of validated skills?** **Yes to 100,000 prototype skills** (2.9 µs best / 363 µs worst selective family / 1,955 µs no-selectivity floor), but **no**: incremental updates do not exist, so knowledge changes require a full rebuild.
4. **Does compressed knowledge reliably reject unfamiliar inputs?** **Unchanged from V7 — no.** Standalone compressed models still show 38–54% OOS FAR (REC-08). Track D was not executed.
5. **Has semantic escalation become cheaper?** **No measurement.** Track E not executed; the 12.01 ms / 1.09 GiB baseline is only reconciled, not improved.
6. **Can it learn useful behaviour from real teachers?** **Not newly demonstrated.** V7's real `e5-small` experiment (75.67% student accuracy, 96.25% post-hoc label precision) is verified intact; V8 added nothing.
7. **Does teacher dependence decrease as knowledge accumulates?** **Unverified**, and V6's own economics artifact contradicts the narrative (`adaptive_breaks_even_vs_always_e5: false` at every volume). This deserves to be treated as an open, possibly negative, research question.
8. **Does it generalize beyond cached inputs?** **Unverified.** Track F/G not executed.
9. **Can it reject contaminated learning candidates?** **Unverified.** No contamination sweep was run.
10. **Does it preserve knowledge over long operation?** **Unverified.** 12 s is a load test (REC-04).
11. **Can it run reliably on low-cost hardware?** **Unverified.** No ARM64 build, no constrained-container run. The index's 43 MiB at 100K skills is the only relevant positive datum.
12. **Are REST, MCP and CLI consistent?** **Unverified in V8**; V7's parity tests are present and pass, and `CompiledDomainIndex` is shared, but no V8 parity run was made.
13. **Can external developers reproduce the results?** **Yes for Track C**: one `cargo run -p alr-models --release --example v8_massive_index` reproduces the whole matrix; a second run reproduced every p50 within ±6% and every parity value bit-identically.
14. **Which limitations remain scientifically unverified?** Everything in Tracks B, D, E, F, G, H (except the evidence-churn item), I, J, K, L — enumerated per item in the tracker.
15. **Five largest remaining bottlenecks, ranked by measured impact:**
    1. **No incremental index updates.** A single skill promotion invalidates the whole index; at 100K skills a rebuild is the dominant cost of any knowledge change. Measured index build: 35.98 ms at 1K (V7), and build latency grows with bank size — while query latency does not.
    2. **High-overlap banks lose coverage under retrieval** (coverage 0.346 → 0.077 at 1K shared vocabulary, 0.467 → 0.200 at 10K, false accepts unchanged at 0). Posting-level pruning (WAND/MaxScore) plus a tighter per-skill bound would recover most of it; both are unimplemented.
    3. **Compressed artifacts are not open-world engines** (38–54% standalone FAR) and the unified artifact that would fix it does not exist.
    4. **Semantic escalation is still ~12 ms and >1 GiB**, i.e. two to three orders of magnitude above the sparse path; it is the only path that makes ALR unsuitable for edge hardware.
    5. **The runtime is still monolithic**: `alr-cli` links browser, games, trading, perception and the embedded playground into one 11,413-line binary, so no honest footprint claim can be made until `alr-serve` exists.

---

## 5. Regression status (§53)

```text
cargo fmt --all --check                                                   → clean (exit 0)
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
                                                                          → clean (exit 0)
cargo test --workspace --no-fail-fast --locked                            → 673 passed, 1 failed, 1 ignored (exit 101)
```

* The 1 failure is the pre-existing flaky latency assertion described in §3.6; it was reproduced in isolation (fail 1540 µs, fail 2175 µs, pass, pass) and is unrelated to the changed crate path.
* Workspace-wide `clippy --all-targets --all-features` **was** executed in V8 and is clean, so the changed crate does not disturb any workspace lint (14.5 s incremental).
* V7's suite was 670 passing; V8 adds 4 (`compiled_store::v8_retrieval_tests`), so 673 passing + 1 failing = 674 tests in the changed tree.

New tests, all passing:

| Test | What it pins |
|---|---|
| `massive_retrieval_agrees_with_exhaustive_scan` | 120-skill bank: `matched`, `intent`, `skill_id` identical to exhaustive for every query, and an unrelated input abstains in both modes |
| `high_fanout_bank_falls_back_to_exhaustive_evaluation` | when no term is selective, stage 1 keeps every skill and the decision is identical |
| `revoked_skill_is_never_returned_by_retrieval` | a revoked skill is absent from the index and can never be returned |
| `small_banks_keep_the_exhaustive_path` | below the threshold, `Auto` is the V7 scan; forcing retrieval still agrees |

---

## 6. What the next session should do first

1. **Incremental index updates** (§15) — the highest-impact gap this work exposed: the query path is now fast enough that index maintenance is the bottleneck.
2. **Posting-level safe pruning** (WAND/MaxScore with block maxima) to recover the shared-vocabulary coverage loss, with a differential test proving decision equivalence.
3. **`alr-serve` headless binary + measured footprint** (§8–§10) — without it, no V8 weight/size claim can be made at all.
4. **Re-freeze V7 artifacts or state plainly that they cannot be frozen** (P0.4) — and then complete the evaluator formats (P0.5). Independent evaluation is unreachable until both exist.
5. **Staged soak and Docker runtime verification** on a host that can actually sustain them, with the 12-second load test retired as evidence.

None of these is marketing, SEO or commercial work.
