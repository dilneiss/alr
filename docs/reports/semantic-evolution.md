# Semantic Evolution Report

Date: 2026-11-27  
Scope: Kit-JEV catalog, `/v1/systemone` typed decisions (`choice`, `noul`, `score`).

## 1. What changed

Two correctness issues were fixed before any accuracy work:

1. **Non-deterministic `Choice`.** `evaluate_choice` used `HashMap` iteration and selected the
   first maximum probability. Tied options could change between processes. The engine now uses
   ordered maps for score accumulation and softmax, and breaks ties by option name.
2. **Abstention counted as agreement.** The Kit comparison treated `Noul = 0.5` as `true` because
   it used `noul >= 0.5`. A probability of exactly 0.5 is no decision. The comparison now returns
   `Correct`, `Incorrect` or `Abstain`; abstentions are excluded from the accuracy denominator and
   reported as reduced coverage.

A read-only diagnostic runner was added:

```bash
cargo run -p alr-cli --example kit_diagnose > data/audit/kit-diagnose.json
```

It executes the same catalog as `run_all`, records every mismatch with instructions/state, and
prints per-primitive and per-category metrics. It does not modify the answer key or train on it.

## 2. Measured result

| Metric | Value |
| :--- | ---: |
| Models executed | 83 / 83 |
| Typed questions | 2,053 |
| Answer-key checks | 1,431 |
| Correct | **511** |
| Abstained | **527** |
| Incorrect | **393** |
| Coverage | **63.2%** |
| Accuracy on decided | **56.5%** |
| Raw agreement if abstention is counted as wrong | **35.7%** |

The previous public figure (702/1,431 = 49.1%) counted 340 abstentions as correct “yes” answers. It
also varied between runs (695–702) because of the `Choice` tie bug. The new result is stable across
repeated runs; `test_kit_metrics_are_deterministic_and_separate_abstention` enforces this.

## 3. Diagnosis by primitive

| Primitive | Checks | Correct | Abstained | Coverage | Accuracy on decided | Main error |
| :--- | ---: | ---: | ---: | ---: | ---: | :--- |
| `choice` | 724 | 383 | 0 | 100% | 52.9% | 329 wrong classes |
| `noul` | 615 | 50 | 527 | 14.3% | 56.8% | 24 false positives, 14 false negatives |
| `score` | 92 | 78 | 0 | 100% | 84.8% | 14 outside ±1 tolerance |

`Noul` is the dominant limitation: it abstains on 85.7% of checks. When it does decide, accuracy is
only 56.8%. Forcing 0.5 to “false” would raise agreement on this key but would violate the
abstention rule and would be tuning to the evaluation set; it was not done.

Worst categories by raw agreement: `confianca` (33.6%), `atendimento` (38.9%), `casa-jogos` (40.0%),
`imediata` (40.5%), `educacao` (42.0%). `juridico` reached 100% on 51 checks, but that category is
small and must not be generalized to legal decisions.

## 4. Hypotheses for the next phase (not yet validated)

These are hypotheses. None has been accepted as an improvement without a frozen holdout.

1. **Evidence extraction for `Noul`.** Many questions ask whether the state contains a behavior
   (cancel, delete, refund, threat). A generic extractor could separate positive triggers from
   negative examples in the instructions instead of defaulting to 0.5. Risk: instruction examples
   can themselves match the state and create false positives.
2. **Calibrated abstention.** Keep 0.5 only when positive and negative evidence are balanced; use a
   low-confidence decision when one side has evidence and the other has none. Calibration must be
   fitted on a development split and reported on a frozen holdout.
3. **Choice criteria normalization.** 329 errors suggest lexical overlap is insufficient. Synonyms,
   entity normalization, negation and “none of the options” detection are candidate features.
4. **Score consistency.** 84.8% is the strongest primitive; the remaining 14 errors should be
   inspected for scale inversion and threshold ambiguity before changing the model.

## 5. Benchmark contamination risks

- The exact-preset shortcut was removed from the default path. It now exists only under the
  explicitly named `JevTypedJudgeEngine::demo()` constructor used by preset presentation tests; the
  API, Kit runner and diagnostic tool use `new()`. A regression test asserts that `new()` does not
  return the preset's stored ID/model.
- The Kit answer key is an evaluation artifact. It must not become a training set. Any future rules
  derived from it must be validated on a separate, frozen holdout and documented as such.
- Per-app and per-category numbers are descriptive; they are not evidence of production accuracy.

## 6. Status

Implemented and validated: deterministic scoring, abstention-aware metrics, mismatch diagnostics,
regression test.  
Not implemented: semantic holdout, local embeddings/reranker for this path, calibrated probabilities
for `Noul`, OOD detection.  
Not tested: live Qdrant retrieval, JEV Cloud agreement, non-Portuguese domains.
