# V8 — Evidence Reconciliation (Track A, §5)

**Source revision:** `72aeaf9fdc783e4de5079fa46bb5699bf07a186f` (branch `main`, clean worktree at audit start)
**Worktree snapshot:** `72aeaf9fdc78-447935f3512b0219b430bb50`
**Machine-readable artifact:** [data/audit/v8/v8-evidence-reconciliation.json](../../data/audit/v8/v8-evidence-reconciliation.json)
**Method:** every V7 number was re-read from the machine-readable artifact it cites. Nothing historical was rewritten; every correction below is additive.

---

## 1. Summary of verified V7 baselines

| Measurement | V7 reference | Artifact-verified | Status |
|---|---:|---:|---|
| Continual learning accuracy (5 seeds) | 88.55% ± 0.89% | 0.88547 ± 0.00891 | ✅ verified |
| Full retraining reference | 90.93% | 0.90933 | ✅ verified |
| Gap to full retraining | 2.39 pp | 2.3867 pp | ✅ verified |
| Batch-0 forgetting | 1.93% ± 0.93% | 0.01933 ± 0.00929 | ✅ verified |
| Simulated-oracle reduction | 48.11% | 0.48112 ± 0.00074 | ✅ verified |
| Real E5 teacher student accuracy | 75.67% | 0.75667 (293/300 accepted, 96.25% post-hoc label precision) | ✅ verified |
| Warm cache p50 | 0.7 µs | 0.7 µs / 1,248,439 rps | ✅ verified |
| JEV headless unique p50 | — | 40.9 µs / 20,463 rps | ✅ verified |
| SystemOne 3-primitive | 8.67 µs mean | **51.52 µs mean / 40.7 µs p50** | ❌ not reproduced (REC-06) |
| Semantic suite | 156/156, 100% | 156 cases, 12 categories, 100% both languages | ✅ verified (REC-05 wording) |
| Banking77 int8 | 88.55% | 0.88550 | ✅ verified |
| Banking77 int8 size | 3.10 MiB | **3.10 MiB RAM / 2.60 MiB disk** | ⚠️ unit conflation (REC-02) |
| CLINC150 int8 | 90.53% | 0.90533 | ✅ verified |
| CLINC150 int8 size | 7.28 MiB | **7.28 MiB RAM / 6.78 MiB disk** | ⚠️ unit conflation (REC-02) |
| E5 semantic p50 | 12.01 ms | 12,014.6 µs, 60 samples | ✅ verified |
| E5 process peak RSS | ~1.17 GB | 1,169,784,832 B = 1.17 GB = 1.09 GiB | ✅ verified (unit note) |
| Soak | "12 s" | duration_secs 12, 332,533 requests, 0 errors | ✅ verified as a **load test** |
| Docker minimal ELF | 17.13 MiB | 17,967,120 B | ✅ verified |
| Docker live container | Incomplete | `live_container_rest_mcp_restart_verified: false` | ✅ disclosed |
| 23-crate matrix | 23/23, 296 tests | 23 listed, **7 with zero direct tests** | ❌ overstated (REC-07) |
| Workspace tests | 670 passed / 0 failed / 1 ignored | re-run in V8 (see final report) | re-measured |

---

## 2. Discrepancies, root causes and corrections

### REC-01 — V6 oracle reduction: 26.9% vs 0.93%
`v6-continuous-learning.json` only stores absolute counters: 14,861 oracle queries for 15,000 arrivals → **0.93%**. No V6 artifact expresses 26.9%. Both numbers were presented as if they described the same strategy; in fact 26.9% is unattributed.
**Corroborating negative finding:** `v6-teacher-economics.json` reports `adaptive_breaks_even_vs_always_e5: false` at every volume (100 → 100,000 queries) and adaptive total CPU of ~237 s versus 1.5 s for always-on local `e5-small` at 100 queries. Any V6 claim that adaptive teacher routing was economically superior contradicts that artifact.

### REC-02 — RAM footprint reported as artifact size
The V7 compression table quoted `memory.ram_mib` (`B77 i8 3.10`, `B77 i4 2.19`, `CLINC i8 7.28`, `CLINC i4 5.63`) in a column readers reasonably read as serialized size. The artifact contains both fields; serialized sizes are 2.60 / 1.69 / 6.78 / 4.62 MiB. **All future tables must print `disk_mib` and `ram_mib` in separate columns.**

### REC-03 — Knowledge budget vs process RSS
The artifact's model accounting (`total_ram_bytes`) is single-digit MiB while the same run peaked at **528 MiB** RSS, and the semantic run peaked at **1.09 GiB**. These are different quantities and were mixed. V8 reports eight distinct budgets (serialized, loaded, cache, replay, training, semantic, process, container) and does not claim a process-wide guarantee from logical accounting.

### REC-04 — "Twelve-second stability"
The artifact is internally consistent (`duration_secs: 12`, 12 one-second samples, 332,533 requests, 0 errors, MCP peak 13.83 MiB). The defect is the word "soak". A 12-second run cannot detect heap growth, fd leaks, WAL growth or slow degradation. V8 renames this a **load test** and states that the 10-minute / 1-hour / 6-hour / 24-hour stages were never executed.

### REC-05 — Phenomena count
Tracker: "18 linguistic phenomena". Artifact `by_category`: **12** categories (adversarial_negation_swap, ambiguous_hedging, clear_imperative, conditional_guard, contradictory_evidence, contrast_clause, double_negation, hypothetical, multi_intent, negated_command, outcome_negation_valid, quoted_speech), 156 cases, 100% on EN and PT-BR.

### REC-06 — SystemOne 8.67 µs is not in the artifact
`v7-performance.json → jev_and_systemone.systemone_ask_with_service_64_variants` reports 640 samples, p50 **40.7 µs**, mean **51.52 µs**, 19,391 req/s. The 8.67 µs / 115,287 rps figure appears nowhere in the artifact. It may come from a differently-scoped earlier run (for example raw primitive evaluation without request/response conversion), but that scene is not reproducible from the committed evidence.

### REC-07 — "23/23 crates functionally verified"
Seven crates report `passed: 0` direct tests: `alr-validation`, `alr-world`, `alr-improvement`, `alr-multiagent`, `alr-llm`, `alr-transfer`, `alr-mcp`. Their code paths are exercised indirectly by other crates' integration suites, but "listed as passed" is not the same as "has functional coverage". 16/23 crates carry direct tests (296 passing tests total).

### REC-08 — Compressed OOS FAR range
`oos_far_at_065` across the Pareto entries takes **0.38, 0.44, 0.50, 0.54 and null**. The quoted "44%–50%" is a slice of the frontier, not the frontier, and several configurations were never measured for rejection at all. The architectural conclusion (standalone compressed models are not open-world engines) is unaffected — it is in fact strengthened.

### REC-09 — Two metrics named "contrast clause"
`contrast_clause_accuracy = 0.857 (12/14)` (strict routing) and `by_category.contrast_clause.accuracy = 1.0 (14/14)` (category accuracy) coexist in one artifact. Both are real; the report quoted only the smaller one alongside a 100% category claim, which reads as a contradiction.

### REC-10 — Docker (verified as disclosed)
Image build and ELF size are verified; container runtime behaviour (REST, MCP, restart, persistence, revocation, rollback, graceful shutdown, non-root, resource limits) was never executed because the host WSL2 VM wedged. V7 disclosed this correctly. It stays **blocked** in V8.

### REC-11 — Optimizations vs production paths
`CompiledDomainIndex` is reachable from production code, but the published 1..1,000-skill scaling curve was produced from benchmark-only synthetic skills with unweighted prototypes. That is a benchmark of the index, not of trained knowledge, and no V7 artifact measures 1,000 real trained skills (no such bank exists in the repository). V8 separates four labelled workload families for this reason.

### REC-12 — Evaluator format coverage (blocked)
V8 P0.5 — verifying that the independent evaluator can load ALRCS1, ALRCS2, CompressedSparseV2, CompiledDomainIndex, Open-World V3, calibration bundles, cascade v2, continual checkpoints, ordinal predictors and structured predicates — was **not performed** in this session. It is carried forward as blocked, not as done.

---

## 3. What this reconciliation changes in V8

1. **Every new number is labelled with its denominator**: family kind (real class / synthetic), split, sample count and percentile method.
2. **RAM and disk are never printed in the same column.**
3. **"Soak" is reserved for measured, staged durations**; short runs are called load tests.
4. **A metric name is a contract**: two different denominators get two different names (`strict_routing_accuracy` vs `category_accuracy`).
5. **Coverage and correctness are separated**: coverage (matched fraction), selective accuracy and false acceptance are always reported together, because V8's retrieval path changes coverage before it changes labels.
