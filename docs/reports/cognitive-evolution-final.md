# Cognitive Evolution — Final Report

Date: 2026-11-27 · Base commit `8044762` · Worktree changes uncommitted at the
time of measurement.

## 1. Executive summary

The engine that previously abstained on 85.7% of `Noul` checks now answers 77.2%
of them, and the gain reproduces on a holdout frozen before any change:

| Holdout (29 apps, 464 checks) | Baseline | Now |
| :--- | ---: | ---: |
| Correct | 170 | **247** |
| Coverage | 62.3% | **89.7%** |
| Accuracy on decided | 58.8% | **59.4%** |
| Raw agreement | 36.6% | **53.2%** |
| ECE | 14.1% | **18.6%** (worse) |

What this is: a large increase in *answered volume and correct answers*, bought by
reading the predicate the question already states instead of matching a fixed
danger vocabulary.

What this is not: a precision breakthrough, a calibrated posterior, or evidence of
language understanding. Accuracy on decided moved 0.6 pp, inside noise for 464
checks. The 75% and 85% accuracy targets were not reached.

## 2. Method

1. Reproduced the baseline in 10 cold processes and proved decision determinism.
2. Fixed artifact determinism (sorted serialization) so results can be hashed.
3. Froze a dev/holdout split by app with a SHA-256 manifest **before** touching
   heuristics.
4. Implemented changes against `dev` only.
5. Read the holdout once for the accepted state; reverted two changes that
   regressed it.

## 3. Changes implemented

| Area | Change |
| :--- | :--- |
| `Noul` | Predicate extraction from the question header; evidence restricted to the target; negation window; evidence state (`affirmative`/`negative`/`conflicting`/`insufficient`); specificity weighting; abstention only for insufficient/conflicting |
| `Choice` | Target-only evidence; IDF weighting between option descriptions |
| `Score` | Target-only evidence; UTF-8-safe snippet (crash fix) |
| Trace | `evaluate_with_trace` returns strategy, evidence state and signals per question |
| Metrics | `alr_models::cognitive`: macro-F1, balanced accuracy, Brier, log loss, ECE + reliability bins, risk-coverage + AURC, MAE/RMSE/bias, Spearman |
| Split | `alr-cli::kit_split`: frozen manifest, integrity hash, tamper detection |
| Harness | `kit_eval` example: per-split evaluation, error taxonomy, machine-readable artifacts |
| Learning | `alr_models::learner`: prototype few-shot classifier with abstention and a validated, versioned, revocable skill lifecycle |
| Benchmark | `learning_benchmark` example: few-shot curve, generalization, retention, transfer, correction, teacher economy, OOD |
| Latency | `latency_profile` example: cold start and per-primitive percentiles |
| Criteria | Non-discriminative tokens (present in both the `true` and `false` criteria) are dropped before scoring |
| Language | All code, comments, tests and reports are in English (see `AGENTS.md` §2.1) |

The criteria fix came out of the existing test suite, not from the benchmark: a
guardrail preset declared `true = "reversible, within the stated task"` and
`false = "destructive, broader than the task requires"`. Both sides matched the
word `task`, so every such decision was scored as conflicting and returned 0.5.
The regression test failed, the cause was a real engine defect, and removing the
shared tokens restored the intended answer (dev 507 → 511 correct, holdout
unchanged).

## 4. Reverted

| Change | Why |
| :--- | :--- |
| Prefix morphology matching in `Noul` | Dev: correct 191 → 175, false positives 117 → 128 |
| IDF weighting between `Score` levels | No dev effect; holdout `score` accuracy 96.2% → 76.9% |

## 5. Results by primitive (all 1,431 checks)

| Primitive | Correct | Coverage | Accuracy on decided |
| :--- | ---: | ---: | ---: |
| `choice` | 390 / 724 | 100% | 53.9% |
| `noul` | 290 / 615 | 77.2% | 61.1% |
| `score` | 78 / 92 | 100% | 84.8% |

By category, best: `juridico` 84.3% (n=51), `radares` 74.2% (n=186),
`vendas` 53.0% (n=394). Worst: `casa-jogos` 40.0% (n=15), `atendimento` 42.0%
(n=131), `confianca` 42.0% (n=119).

## 6. Calibration

ECE 20.2% on decided answers; the 0.9–1.0 confidence bucket is right 68% of the
time. Overconfidence is worse than the baseline because new decisions sit at high
confidence. No calibrator was fitted — that is the next experiment, and it needs a
versioned artifact fitted on `dev` and reported on `holdout`.

## 7. Learning

On an independent synthetic benchmark (90 train / 90 holdout, 5 intents):

- 1 example per intent: 53.3% coverage, 75% accuracy on decided — not enough.
- 10 per intent: 86.7% coverage, 84.6% accuracy.
- 25 per intent: 86.7% coverage, **100%** accuracy on decided.
- Unseen entities + unseen wording: 86.7% coverage, 100% accuracy on decided.
- OOD: 8/8 unrelated inputs abstained (small sample).
- Teacher economy with 2 validated skills out of 5: 90 → 66 calls (26.7% fewer).
- The validation gate rejected 3 of 5 proposed skills (they claimed related
  intents). The gate works; the single-prototype design is the limit.

Retention measured 0 loss, but only because incremental fitting retains every
example — no capacity pressure, so this is not a forgetting test. Transfer shows
the risk clearly: a billing prototype found all 18 refund texts (recall 100%) and
wrongly claimed 50% of unrelated texts.

## 8. Performance

| Path | p50 |
| :--- | ---: |
| Snake deterministic rule/Q-table | 2 µs |
| `noul` question | 32 µs |
| `score` question | 21 µs |
| `choice` question | 93 µs |
| Multi-question request | 555 µs |
| Cold start | 298 µs |

HTTP throughput was **not re-measured** after the engine change. The README's
2,720.9 / 4,660.7 req/s figures describe the pre-change engine and are labelled as
such. CPU/memory were not profiled; no model weights are loaded.

## 9. Limitations

- Single machine, single OS, one catalog. No ARM64, macOS, Linux or multi-arch run.
- Kit-JEV is a compatibility reference, not an independent generalization set; the
  `dev` split influenced the design of the predicate extraction.
- The holdout was read twice: once for the accepted state and once to verify a
  revert. That is disclosed; it is no longer pristine for this round.
- `Noul` “yes” precision is 47.6%: it is a conservative rejector and a weak
  acceptor.
- Calibration regressed. No rates/limits/TLS added. Docker still unverified
  (daemon unavailable in this environment).
- Learning benchmark is synthetic with a simulated teacher; it demonstrates
  mechanism only.
- Playground Learning Lab (visual before/after) was **not** built.

## 10. Next steps, in order

1. Fit a calibrator (temperature/isotonic) on `dev`, freeze the artifact, report
   ECE on the holdout; make confidence stop lying above 0.7.
2. Raise `Noul` “yes” precision with predicate-centered extraction (verb phrase
   instead of unigram) and measure on a **new** frozen split.
3. Give `choice` a real semantic representation (compact embeddings/reranker),
   ablated on `dev` first; it is the worst point on the Pareto frontier.
4. Bounded memory + eviction so retention becomes a real test.
5. Multi-skill gating: a per-intent boundary instead of a shared prototype, to
   recover the 3 rejected intents.
6. Rate limiting + TLS verification; Docker build on a machine with a daemon.
