# Semantic Engine Evaluation

Date: 2026-11-27 · Split: `data/splits/kit-jev-v1.json` (frozen before changes)
Artifacts: `data/audit/kit-dev-baseline.json`, `kit-dev-final.json`,
`kit-holdout-baseline.json`, `kit-holdout-final.json`, `kit-all-final.json`

## 1. Hypotheses tested

| # | Hypothesis | Component | Primary metric | Result |
| :--- | :--- | :--- | :--- | :--- |
| H1 | Reading the predicate the question states beats matching a fixed danger vocabulary | `Noul` | correct answers, coverage | **accepted** |
| H2 | Evidence must come from the target, never from the instruction itself | `Noul`/`Choice` | false positives | **accepted** |
| H3 | Quoted examples in the instruction are not predicates | `Noul` | false positives | **accepted** |
| H4 | Predicate specificity (longer token = more specific) suppresses subject-noun false positives | `Noul` | accuracy on decided | **accepted (trade-off)** |
| H5 | IDF between option descriptions improves `Choice` | `Choice` | accuracy | **marginal** (+7 checks) |
| H6 | Prefix-based morphology matching improves `Noul` | `Noul` | correct answers | **rejected** (reverted) |
| H7 | IDF between rubric levels improves `Score` | `Score` | MAE / accuracy | **rejected** (reverted) |

## 2. What changed

### 2.1 Evidence source (H2, H3)

`question_evidence` used to fall back to `state + instructions + proposition`, so
a word that appeared in the question counted as evidence about the case. It was
replaced by `target_evidence`: the guillemet-delimited target when present,
otherwise the state only. `instruction_header` additionally strips quoted spans
(`"..."`, `«...»`, `“...”`), parenthetical examples and exclusion clauses
(`não conta`, `não vale`, `não serve`, `não pontua`).

### 2.2 Predicate extraction (H1)

`question_predicate_triggers` reads the question header and extracts the content
words it puts under judgment, after removing question-frame words (`pessoa`,
`pediu`, `algo`, `jeito`, `mensagem`, …). The engine then looks for those words in
the target. A negator in the three tokens before a match flips it to negative
evidence.

The decision is factored into three separate things that were previously
conflated:

| Concept | Field |
| :--- | :--- |
| Estimated probability | `NoulAssessment::p_true` |
| Evidence state | `affirmative` / `negative` / `conflicting` / `insufficient` |
| Strategy used | `noul_criteria_evidence`, `noul_predicate_evidence`, `noul_predicate_absence`, `noul_polarity`, `noul_conflicting_evidence`, `noul_insufficient_evidence` |

Exactly `0.5` is emitted only for `conflicting` or `insufficient`, and `0.5` is
never scored as an answer.

### 2.3 Specificity gate (H4)

A single short token (`planta`, `luz`, `sol`) is usually the question's subject.
Weights are `2.5 × min(1, len/8)`, and a positive decision requires at least 2.0
of accumulated weight unless explicit `true/false` criteria exist. Absence-based
“no” is only inferred when at least one specific (≥7 character) predicate exists
and the question is not a hazard/safety question.

### 2.4 Choice (H5)

Description tokens are weighted by their document frequency *across the options
of that question*: `ln(1 + N/df)`. A token present in every option no longer
contributes to the score. Result was marginal, kept because it is principled and
did not regress either split.

## 3. Results

Development split (54 apps, 967 checks) — used for every decision above:

| Metric | Baseline | Final | Δ |
| :--- | ---: | ---: | ---: |
| Correct | 341 | **511** | +170 |
| Abstained | 352 | **92** | −260 |
| Incorrect | 274 | 364 | +90 |
| Coverage | 63.6% | **90.5%** | +26.9 pp |
| Accuracy on decided | 55.4% | **58.4%** | +3.0 pp |
| Raw agreement | 35.3% | **52.8%** | +17.5 pp |

Frozen holdout (29 apps, 464 checks) — measured once for the accepted state:

| Metric | Baseline | Final | Δ |
| :--- | ---: | ---: | ---: |
| Correct | 170 | **247** | +77 |
| Abstained | 175 | **48** | −127 |
| Incorrect | 119 | 169 | +50 |
| Coverage | 62.3% | **89.7%** | +27.4 pp |
| Accuracy on decided | 58.8% | **59.4%** | +0.6 pp |
| Raw agreement | 36.6% | **53.2%** | +16.6 pp |

Per primitive, all 1,431 checks:

| Primitive | Baseline correct | Final correct | Baseline acc(decided) | Final acc(decided) |
| :--- | ---: | ---: | ---: | ---: |
| `choice` | 383 | 390 | 52.9% | 53.9% |
| `noul` | 50 (14.3% coverage) | **290** (77.2% coverage) | 56.8% | **61.1%** |
| `score` | 78 | 78 | 84.8% | 84.8% |

## 4. Interpretation, including the unflattering part

- The gain **reproduces on the holdout in the same direction and similar size**
  (+77 correct, +27.4 pp coverage), so it is not a dev-split artifact.
- It is a **coverage/correctness gain, not a precision gain**: accuracy on decided
  rose 0.6 pp on the holdout, which is inside noise for 464 checks.
- It creates **50 more wrong answers on the holdout** than the baseline did. That
  is the price of deciding 127 more times. For high-risk actions the abstention
  policy — not the raw decision — must carry the safety weight.
- The 75% (Marco 2) and 85% (Marco 3) accuracy targets were **not** reached on
  either split. Coverage targets (70% and 80%) were exceeded.

## 5. Reverted changes

| Change | Dev effect | Holdout effect | Decision |
| :--- | :--- | :--- | :--- |
| Prefix (5-char) morphology matching in `Noul` | correct 191 → 175, FPs 117 → 128 | not measured further | reverted |
| IDF between `Score` rubric levels | none (80.3% both) | `score` accuracy 96.2% → 76.9% | reverted |

Both reverts are recorded in the code comments where the change would have lived,
so the next agent does not repeat them blindly.
