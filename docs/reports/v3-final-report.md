# V3 — Final Report

Snapshot: `ac76463` + uncommitted worktree · engine `alr-semantic-v3`
Date 2026-11-27 · Windows 11, i7-13650HX, release build

## 1. Results table

| Metric | Previous | Current | Delta | Dataset | Evidence |
| :--- | ---: | ---: | ---: | :--- | :--- |
| Dev correct (967) | 511 | 511 | 0 | kit dev | `v3-dev.json` |
| Dev coverage | 90.5% | 90.5% | 0 | kit dev | `v3-dev.json` |
| Dev ECE | 22.6% | **11.5%** | −11.1 pp | kit dev | `v3-dev.json` |
| Dev errors at ≥0.80 | 205/547 | **44/169** | −161 | kit dev | `v3-dev.json` |
| Dev conditional error at ≥0.80 | 37.5% | **26.0%** | −11.5 pp | kit dev | `v3-dev.json` |
| Dev AURC | 0.357 | 0.348 | −0.009 | kit dev | `v3-dev.json` |
| Validation ECE | 17.7% | **14.7%** | −3.0 pp | kit validation | `v3-validation.json` |
| Historical holdout ECE | 18.6% | **13.2%** | −5.4 pp | kit hist. holdout | `v3-historical-holdout.json` |
| Historical holdout accuracy | 59.4% | 59.4% | 0 | kit hist. holdout | `v3-historical-holdout.json` |
| Choice dev accuracy | 53.0% | 53.0% | 0 | kit dev | `v3-dev.json` |
| Choice log loss | 6.91 | 6.91 | 0 | kit dev | `v3-dev.json` |
| Noul dev "yes" precision | 47.9% | 47.9% | 0 | kit dev | `v3-dev.json` |
| Score dev MAE | 1.327 | **0.797** | −0.53 | kit dev | `v3-dev.json` (metric bug fixed) |
| Score dev Spearman | 0.165 | **0.233** | +0.07 | kit dev | `v3-dev.json` (metric bug fixed) |
| HTTP p50 @ c=50 | 10.03 ms | 11.24 ms | +1.21 ms | 5,000 req | `v3-http-c50.json` |
| HTTP throughput @ c=50 | 4,660 req/s | 4,159 req/s | −10.7% | 5,000 req | `v3-http-c50.json` |
| Engine p50 (noul) | — | 25 µs | — | 16,380 samples | `v3-latency.json` |
| Bounded memory, cap 32 FIFO | n/a | 60% retained | — | synthetic | `v3-bounded-memory.json` |
| Bounded memory, cap 32 diversity | n/a | **100% retained** | — | synthetic | `v3-bounded-memory.json` |
| Workspace tests | 560 | **582** | +22 | — | `cargo test --workspace` (0 failures) |

## 2. What was achieved

1. **Metric integrity.** Every evaluation now carries a run id, git SHA, dataset
   hash, engine version, toolchain and hardware; five arithmetic identities are
   enforced in code and in tests. Two real metric defects were found and fixed
   (Score scored against `0.0` for array keys; transfer "accuracy" that was really
   recall).
2. **Calibration.** A versioned calibration layer with five candidate methods,
   fitted on a dedicated partition and selected on a disjoint validation partition.
   ECE roughly halved on every partition; high-confidence errors fell from
   205/547 to 44/169 on dev, and the *conditional* error rate at ≥0.80 also fell.
3. **A real evaluation schema.** `dev / calibration / validation / sealed_final /
   historical_holdout`, disjoint by construction, frozen with an integrity hash,
   with the sealed partition guarded by an explicit opt-in and an access log.
4. **Bounded memory.** Capacity-limited store with four eviction policies and a
   measured 40 pp forgetting gap between naive and diversity/random replacement.
5. **Cognitive-security tests.** Seven tests covering self-promotion, poisoning,
   revocation, artifact-version rejection, OOD abstention and sealed access.
6. **Fresh HTTP numbers.** Four concurrency levels, 16,000 requests, 0 failures.

## 3. Targets not met

| Target | Result |
| :--- | :--- |
| ECE below 10% | 11.5% dev / 14.7% val / 13.2% holdout — **missed** |
| Choice raw agreement above 65% | 53.0% — **missed** |
| Noul affirmative precision above 75% | 47.9% — **missed** |
| Independent-set accuracy above 75% at 80% coverage | 59.4% at 89.7% on the historical holdout; sealed not evaluated — **missed** |
| Embeddings / NLI ablation | **not run** (no model artifact, no registry access) |
| Learning on representative data | **not run** (synthetic only) |
| Learning Lab UI, SDKs, binaries, Docker, SBOM | **not implemented / blocked** |

## 4. Regressions and rejected work

- **HTTP sequential throughput** fell 2,720 → 2,166 req/s and saturated throughput
  4,660 → 4,159 req/s. Cause: more work per `Noul` question. Accepted, because the
  coverage gain (14.3% → 77.9%) is the whole point; disclosed in the README.
- **Calibration cannot fix Choice**: with 53% accuracy, a calibrated 0.7 is still
  usually wrong. Documented rather than hidden.
- **Prefix morphology** and **IDF between Score levels** remain rejected from the
  previous round and were not retried.

## 5. Hypotheses not proven

- "Shared criteria tokens can be dropped safely." True for the guardrail case that
  motivated it (+4 dev correct, holdout unchanged), but the briefing's warning
  stands: `authorized deletion` vs `unauthorized deletion` differ by exactly the
  token a symmetric filter might drop. No test covers that pair yet.
- "Diversity-based eviction is better than random replacement." Both scored 100% on
  this dataset; the experiment cannot separate them.

## 6. Limitations of this round

- The sealed partition was **not** evaluated, so no number here is a fully blind
  final measurement. The agent that wrote the split also knows its membership; the
  control is procedural.
- The historical holdout has been consulted before and is labelled as such.
- Calibrators are fitted on pt-BR Kit checks only; applying them elsewhere is not
  validated and is not done.
- All learning results are synthetic with a simulated teacher.
- No Docker, no dependency scanning, no rate limiting, no TLS verification.
- `choice` remains the dominant error source and the only primitive where the
  briefing's semantic hypothesis is testable — and it was not tested.

## 7. Next priorities

1. Run `sealed_final` from a clean machine; publish that number as the only final
   one.
2. Integrate one pinned ONNX encoder for Choice reranking, ablated on dev and
   accepted only if it survives the sealed split.
3. Per-domain temperature calibration once the calibration partition exceeds ~1,000
   checks.
4. Learn with a real, licensed corpus and human-validated labels.
5. Wire calibration into the decision policy (with a risk class), instead of using
   it only for reporting.
