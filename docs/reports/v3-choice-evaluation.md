# V3 — Choice Evaluation

Raw: `data/audit/v3-dev.json` (485 checks), `v3-historical-holdout.json` (239)
Snapshot `ac76463` + worktree · engine `alr-semantic-v3`

## 1. Where Choice stands

| Partition | Checks | Correct | Accuracy | Coverage |
| :--- | ---: | ---: | ---: | ---: |
| dev | 485 | 257 | 53.0% | 100% |
| historical holdout | 239 | 133 | 55.7% | 100% |
| validation | 70 | 38 | 54.3% | 100% |

Choice is the largest block of absolute errors (206 wrong on dev) and the worst
point on the quality/latency frontier: 78 µs p50 for 53% accuracy.

## 2. Confidence is not merely miscalibrated, it is inverted

Raw `choice` metrics on dev:

| Metric | Value |
| :--- | ---: |
| Brier | 0.166 |
| Log loss | **6.91** |
| Records where the truth received p < 0.001 | **85 / 485 (17.5%)** |

A log loss of 6.91 means the softmax assigns essentially zero probability to the
correct option in a sixth of the cases. That is not a ranking problem you can fix
with a calibrator: the option descriptions are ranked by lexical overlap, and when
the overlap lands on the wrong option it lands there with full confidence.

Calibration still helps the tail (validation ECE 26.6% → 17.2%), and it removes
every error above 0.80 confidence on the validation partition (8 → 0), but it
cannot create signal.

## 3. Error taxonomy (dev)

| Kind | Count |
| :--- | ---: |
| `choice_wrong_class` | 206 |
| `choice_fallback_selected` | 18 |
| `choice_ambiguous_key` | 4 |

`ambiguous_key` is a dataset problem, not a model problem: options that are
semantically identical and labelled as two distinct answers. It is kept visible
instead of being folded into "wrong".

## 4. What was tried and what was not

| Candidate | Status |
| :--- | :--- |
| IDF weighting between options | kept (measured +7 checks in the previous round) |
| Prefix morphology for options | not tried |
| Compact embeddings / reranker | **not evaluated — blocked** |
| Cross-encoder | **not evaluated — blocked** |
| Per-option negative evidence | not implemented |

Embeddings and NLI were not integrated because no model artifact was available
locally with a verified licence, and the environment has no package/model registry
access to fetch one. Rather than fabricate an ablation, this round records the gap.
The infrastructure to run such an ablation exists (`evaluate_partition` accepts any
strategy behind the same record shape), so the experiment is a matter of adding the
model, not of rebuilding the harness.

## 5. Required next experiment

Hypothesis: *a compact multilingual embedding model, used only to rerank the top-3
lexical candidates, improves Choice raw agreement by ≥10 pp at ≤5 ms p95.*

- Primary metric: raw agreement on dev.
- Protection: `noul` and `score` unchanged (they are routed separately), coverage
  not reduced, p95 latency ≤5 ms.
- Dataset: dev for tuning, validation for selection, sealed for the final number.
- Accept only if the gain survives the sealed partition.

This is a hypothesis, not a result.
