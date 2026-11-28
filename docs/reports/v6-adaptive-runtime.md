# ALR V6 — Deterministic Noul, Ordinal Score, Real ONNX Adaptive Execution & Teacher Economics

**Report scope:** P2 deterministic Kleene `Noul` predicate evaluator, `PAVA` cumulative-link `Score`, instrumented end-to-end adaptive inference (real CPU `e5-small` ONNX vs sparse vs cache), and compute/cost break-even  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86` · **Rust:** `1.98.1` (`x86_64` Windows, 20 logical CPUs)  
**Runners & Artifacts:**
- [noul_predicates.rs](../../crates/alr-models/src/noul_predicates.rs) · [jev_playground.rs](../../crates/alr-models/src/jev_playground.rs) · [v6_noul_score_eval.rs](../../crates/alr-cli/examples/v6_noul_score_eval.rs)
- [v6-noul-deterministic.json](../../data/audit/v6/v6-noul-deterministic.json) · [v6-score-ordinal.json](../../data/audit/v6/v6-score-ordinal.json)
- [v6_adaptive_runtime_and_perf.rs](../../crates/alr-cli/examples/v6_adaptive_runtime_and_perf.rs) -> [v6-adaptive-runtime.json](../../data/audit/v6/v6-adaptive-runtime.json) & [v6-teacher-economics.json](../../data/audit/v6/v6-teacher-economics.json)

---

## 1. Deterministic Structured `Noul` Evaluator

`noul_predicates.rs` introduces typed `KleeneExpr` evaluation (Three-valued Kleene logic: `True`, `False`, `Unknown` -> `0.5` abstention) over numeric, percentage, unit-checked duration, ISO/BR date, substring, case-insensitive equality, and composite `all_of` / `any_of` / `not` natural-language instructions.

| Evaluation Suite | Result | Notes |
|---|---|---|
| Deterministic Predicate Suite (`n = 18`) | **18 / 18 (100.0%)** | `p_true = 0.96` / `0.04` on grounded expressions (`between`, dates, durations, short-circuit `any_of`) |
| Ungrounded Abstention Checks (`n = 4`) | **4 / 4 exact (`p = 0.5`)**, **`0` false accepts** | `missing field amount`, `unparseable numeric amount`, `incompatible unit for sla`, `unparseable date next Tuesday` |
| **Kit-JEV v2 Noul** (`dev` `416`, `val` `68`) | `dev`: **62.42% decided** (`77.4%` cov, `48.3%` raw) / `val`: **57.38% decided** (`89.7%` cov, `51.5%` raw) | Unchanged on open-ended lexical pairs lacking explicit structured expressions (`sealed_final_executed = false`) |

---

## 2. Ordinal Cumulative-Link + PAVA `Score` Engine

For `Score` primitives, `OrdinalScorePredictor` computes monotonic cumulative probability thresholds refined via Pool Adjacent Violators Algorithm (`PAVA`), compared against ASSIN 2 real semantic textual similarity (`5` ordinal levels `0..4`, `train = 5,498`, `val = 500`) and three domain severity/risk/priority tasks:

| Benchmark | Model | MAE | RMSE | Bias | Spearman `rho` | Exact Agreement | Within +/-1 |
|---|---|---:|---:|---:|---:|---:|---:|
| **ASSIN 2 Real STS** (`n=500`, 5 levels) | `rubric_baseline` | 1.9225 | 2.0943 | -1.8459 | -0.0538 | 6.6% | 27.0% |
| **ASSIN 2 Real STS** (`n=500`, 5 levels) | **`OrdinalScorePredictor` (PAVA)** | **0.3849** | **0.5549** | **+0.1088** | **0.8067** | **74.2%** | **96.0%** |
| Domain: `incident_severity_5_level` (`n=5`) | `OrdinalScorePredictor` (`3/4` mono) | 0.3519 | 0.7705 | +0.3517 | 0.9000 | 80.0% | 80.0% |
| Domain: `financial_risk_5_level` (`n=5`) | `OrdinalScorePredictor` (`4/4` mono) | **0.0529** | 0.1160 | +0.0523 | **1.0000** | **100.0%** | **100.0%** |
| Domain: `ticket_priority_4_level` (`n=4`) | `OrdinalScorePredictor` (`3/3` mono) | 0.1620 | 0.3164 | +0.1603 | **1.0000** | 75.0% | **100.0%** |

- **Monotonicity check:** `10 / 11 (90.91%)` greedy escalation pairs preserve strict ordering; one subtle 5-level `incident_severity` borderline step remains non-monotone.
- **Kit-JEV v2 Score:** `dev` (`n=66`): `53/66` (`80.3%`, `MAE 0.797`, `rho 0.233`); `val` (`n=6`): `6/6` (`100.0%`, `MAE 0.863`, `rho 0.424`), `sealed_final_executed = false`.

---

## 3. Instrumented Adaptive Runtime Execution (Zero Simulated Timings)

Every timing in [v6-adaptive-runtime.json](../../data/audit/v6/v6-adaptive-runtime.json) uses `DecisionExecutionTrace` and real CPU `ort` `e5-small` ONNX execution (`e5_small_cold_load_ms = 1,684.28 ms`, `no_simulated_timings = true`):

| Dataset (Queries) | Strategy Mode | p50 | Mean | p95 | p99.9 | Req/s | Escalation Rate (ONNX Calls) | Cache Hits | ID Cov / Sel Acc / Raw Acc | OOS FAR |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| **Banking77** (`154`; mixed `231`) | `1_sparse_only` | **54 µs** | 64.7 µs | 121 µs | 235 µs | **14,539** | 0.0% (`0`) | 0 | 80.5% / 96.0% / 77.3% | — |
| | `2_compressed_sparse_f16` | **63 µs** | 77.0 µs | 165 µs | 210 µs | **12,281** | 0.0% (`0`) | 0 | 80.5% / 96.8% / **77.9%** | — |
| | `3_semantic_only_real_onnx` | 5,620 µs | 5,962.3 µs | 8,893 µs | 11,466 µs | 167.7 | 100.0% (`154`) | 0 | 72.7% / 96.4% / 70.1% | — |
| | `4_hybrid_always_onnx` | 5,537 µs | 5,957.9 µs | 8,470 µs | 11,283 µs | 167.7 | 100.0% (`154`) | 0 | 79.9% / 96.7% / 77.3% | — |
| | `5_adaptive_real_onnx_cold` (`conf 0.72`) | 4,715 µs | 3,438.0 µs | 8,054 µs | 12,250 µs | 290.5 | 55.2% (`85/154`) | 0 | 79.2% / 96.7% / 76.6% | — |
| | `6_adaptive_plus_cache_mixed_stream` | **115 µs** | 2,333.4 µs | 7,638 µs | 11,077 µs | 428.0 | 36.8% (`85/231`) | 77 (`33.3%`) | 79.2% / **96.7%** / 76.6% | — |
| **CLINC150** (`180`; mixed `270`) | `1_sparse_only` | **76 µs** | 81.7 µs | 139 µs | 189 µs | **11,318** | 0.0% (`0`) | 0 | 58.0% / 97.7% / 56.7% | **0.0%** (`0/30`) |
| | `2_compressed_sparse_f16` | **86 µs** | 93.9 µs | 154 µs | 211 µs | **9,971** | 0.0% (`0`) | 0 | 62.0% / 97.8% / **60.7%** | **0.0%** (`0/30`) |
| | `3_semantic_only_real_onnx` | 5,337 µs | 5,399.0 µs | 6,941 µs | 7,959 µs | 185.2 | 100.0% (`180`) | 0 | 54.7% / 100.0% / 54.7% | **0.0%** (`0/30`) |
| | `4_hybrid_always_onnx` | 5,516 µs | 5,616.2 µs | 7,215 µs | 8,339 µs | 177.9 | 100.0% (`180`) | 0 | 55.3% / 100.0% / 55.3% | **0.0%** (`0/30`) |
| | `5_adaptive_real_onnx_cold` (`conf 0.75`) | 4,612 µs | 3,518.8 µs | 6,670 µs | 7,971 µs | 283.7 | 63.3% (`114/180`) | 0 | 58.0% / **100.0%** / 58.0% | **0.0%** (`0/30`) |
| | `6_adaptive_plus_cache_mixed_stream` | **140 µs** | 2,305.6 µs | 6,304 µs | 7,627 µs | **432.9** | 42.2% (`114/270`) | 90 (`33.3%`) | 57.5% / **100.0%** / 57.5% | **0.0%** (`0/30`) |

> [!NOTE]
> Honest runtime observation: Applying high confidence gates (`0.72` B77 / `0.75` CLINC) directly to **uncalibrated raw softmax** scores escalates `55.2%–63.3%` of cold queries to ONNX (`p50 ~4.6–4.7 ms`); adding `33.3%` repeat-traffic caching cuts median p50 down to **`115–140 µs`**, whereas calibrated `multiclass_temp` scores (`ECE 0.010–0.013` in [v6-production-certification.md](v6-production-certification.md)) prevent raw underconfidence from triggering unnecessary escalations.

---

## 4. Teacher Economics & Compute Break-Even

Measured compute inputs ([v6-teacher-economics.json](../../data/audit/v6/v6-teacher-economics.json)): CLINC sparse mean `81.7 µs`, local `e5-small` ONNX mean `5.40 ms`, upfront distillation cost `237.0 s` CPU, ONNX package size `932.0 MB`. External cloud API costs below are **disclosed reference model comparisons** (`$0.15/1M` small, `$2.50/1M` frontier @ 350 tokens, `350 ms` RTT — not executed against live cloud providers).

| Query Volume | Local Sparse CPU (`s`) | Adaptive+Cache CPU (`s`) | Adaptive-Cold CPU (`s`) | Always-E5 ONNX CPU (`s`) | Sparse Breaks Even vs E5? | Ref Small Cloud (USD / Wall @10c) | Ref Frontier Cloud (USD) |
|---:|---:|---:|---:|---:|---|---:|---:|
| `100` | 237.0 s | 237.2 s | 237.4 s | **1.54 s** | No | $0.005 / 3.5 s | $0.088 |
| `1,000` | 237.1 s | 239.3 s | 240.5 s | **6.40 s** | No | $0.053 / 35 s | $0.875 |
| `10,000` | 237.8 s | 260.1 s | 272.2 s | **55.0 s** | No | $0.525 / 350 s | $8.75 |
| **`100,000`** | **245.2 s** | **467.6 s** | 588.9 s | 540.9 s | **Yes** (Adaptive breaks even too) | $5.25 / 3,500 s | $87.50 |
| **`1,000,000`** | **318.7 s** | **2,542.6 s** | **3,755.8 s** | 5,400.0 s | **Yes** (`16.9x` less CPU) | $52.50 / 35,000 s | $875.00 |

- **When pure local wins without caveats:** Pure sparse distillation breaks even on total CPU seconds vs always running E5 ONNX at **`~100k` queries** when counting upfront `237s` teacher labeling (`~44k` on marginal serving inference alone vs ~`16k` pure supervised), eliminates `932 MB` of ONNX runtime/weight dependencies from query #1, and delivers `70x` lower single-query latency (`76 µs` vs `5,337 µs`).
- **When NOT to distill:** One-off or low-volume workloads under ~`10k` lifetime queries do not amortize `237s` teacher distillation unless avoiding the `932 MB` ONNX footprint or `<100 µs` latency SLO matters from query #1.
