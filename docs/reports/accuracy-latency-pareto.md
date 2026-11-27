# Accuracy–Latency–Memory Pareto

Date: 2026-11-27 · Release build · `data/audit/latency-profile.json`,
`data/audit/kit-all-final.json`

## 1. Measured points

Quality is measured on the 1,431 Kit checks. Latency is per question, measured in
isolation on the same machine (i7-13650HX, Windows 11, loopback). Nothing here
compares against JEV Cloud or any hosted model.

| Strategy | Quality (accuracy on decided) | Coverage | Latency p50 | Latency p95 | Extra memory |
| :--- | ---: | ---: | ---: | ---: | :--- |
| Deterministic Snake rule/Q-table | not applicable (not semantic) | — | **2 µs** | — | none |
| `score` ordinal rubric | 84.8% | 100% (n=92) | **21 µs** | 49 µs | none |
| `noul` predicate evidence | 60.7% | 76.6% (n=615) | **32 µs** | 107 µs | none |
| `choice` discriminative overlap | 53.9% | 100% (n=724) | **93 µs** | 239 µs | none |
| Multi-question request (Kit) | — | — | **555 µs** | 1.79 ms | none |
| Cold start (first evaluation) | — | — | **298 µs** | — | none |
| HTTP `/v1/systemone` | — | — | 0.35 ms | 0.50 ms | server process |
| Prototype learner, 5 intents | 100% on this synthetic holdout | 86.7% | **not measured** | — | ~51 features |

## 2. What the frontier says

- The semantic gains in this round cost **no model download and no extra memory**.
  `noul` moved from 14.3% coverage to 76.6% while staying at 32 µs p50. The
  cheapest quality improvement available was reading the question correctly, not
  adding a network.
- **`choice` is both the slowest and the weakest primitive.** 93 µs for 53.9% is
  the worst point on the frontier and the obvious next target (embeddings or a
  compact cross-encoder would be justified *there*, and only after an ablation).
- The 2 µs number is a different product surface (Snake policy). Putting it in the
  same column as semantic inference would be the exact misrepresentation this
  project promised to avoid.
- HTTP adds ~300 µs over the engine for a single question, so for small states the
  transport dominates. Optimizing the engine further would not move end-to-end
  latency.

## 3. Memory and CPU

| Item | Observation |
| :--- | :--- |
| Resident memory of the typed engine | No model weights; only per-request strings and small maps |
| Allocation profile | Not instrumented (no heap profiler run) |
| CPU features | No SIMD/AVX2/NEON path enabled for this engine |
| Batch | Not implemented; requests are evaluated one at a time |

These are gaps, not zeroes. The claim “CPU-only, no GPU, no model download” is
supported by the implementation; the claim “memory-efficient” is not measured and
is not made.

## 4. Strategies deliberately not added

Embeddings, ONNX reranking, gradient boosting and cross-encoders were evaluated in
design, not implemented. The rule was: add a component only when a dev-split
ablation shows it beats the simpler path. Nothing here passed that bar, and the
`noul` result shows how much was available without any of them. The next candidate
is a reranker for `choice` only, measured on `dev` and then once on the frozen
holdout.
