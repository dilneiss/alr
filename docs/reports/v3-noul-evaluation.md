# V3 — Noul Evaluation

Raw: `data/audit/v3-dev.json` (416 checks), `v3-historical-holdout.json` (199)
Snapshot `ac76463` + worktree · engine `alr-semantic-v3`

## 1. Current behaviour on dev

| Metric | Value |
| :--- | ---: |
| Checks | 416 |
| Decided | 324 (77.9%) |
| Abstained | 92 (22.1%) |
| Accuracy on decided | 62.0% |
| **Precision of "yes"** | **47.9%** (167 answers) |
| Precision of "no" | 77.1% (157 answers) |
| Recall of "yes" | 69.0% |
| Recall of "no" | 58.2% |

Confusion: TP 80, FP 87, TN 121, FN 36.

The engine is a conservative rejector and a weak acceptor. That asymmetry is a
design consequence, not an accident: predicate absence is treated as negative
evidence with a floor, while a positive answer requires a trigger to actually
appear in the target with enough specificity.

## 2. Error taxonomy (dev)

| Kind | Count | Share of Noul errors |
| :--- | ---: | ---: |
| `noul_negation_false_positive` | 45 | 36.6% |
| `noul_false_positive` | 42 | 34.1% |
| `noul_false_negative` | 22 | 17.9% |
| `noul_negation_miss` | 14 | 11.4% |

Negation accounts for **48%** of Noul errors. The window is three tokens and the
negation words are pt-BR function words; anything longer ("não é verdade que o
cliente pediu reembolso") is missed.

## 3. What changed in this round

- Non-discriminative criteria tokens (present in both `true` and `false`) are
  dropped before scoring. Previously "within the stated task" vs "broader than the
  task requires" both matched `task` and forced 0.5 on every such question.
- Calibration (temperature, fitted on 81 examples): ECE on validation 16.9% →
  11.1%, errors at ≥0.80 confidence 14 → 0. Decisions unchanged.

## 4. Targets

| Target | Result |
| :--- | :--- |
| Affirmative precision above 75% | **not met** (47.9%) |
| Reduce false positives without abstaining on everything | partially: FP 87, abstention 22.1% |
| Negation accuracy measured | measured (48% of errors) |

## 5. Why the target is out of reach with the current representation

The current Noul answer is computed from three signals: explicit criteria, the
question's own predicates, and hazard/safety polarity. All three are bag-of-word
comparisons against the target. The example from the briefing —

```text
Question: Does the customer request a refund?
State:    The customer explicitly said they do not want a refund.
```

— is handled only because `refund` happens to be preceded by a negation within the
window. Change the negation to "never asked for a refund, only a chargeback" and the
mechanism has no notion of the proposition being denied.

A sentence-level entailment step is the honest fix, and it is **not implemented**.
The alternative — more negation dictionaries and wider windows — was rejected
because it is the "growing pile of keyword heuristics" the briefing explicitly
forbids, and because it cannot be validated without a labelled NLI set that this
repository does not have.

## 6. Required next experiment

Hypothesis: *predicate-centered extraction (verb phrase around the matched trigger,
with subject/object and modality) raises "yes" precision from 48% to ≥65% without
raising abstention above 25%.*

- Primary: precision of "yes" on dev.
- Protection: "no" precision not below 75%, coverage not below 75%, calibration ECE
  not above 15%.
- Then, separately: a compact NLI model on the same partition, measured against the
  same numbers, accepted only if it beats the rule-based result on the sealed split.

Both are hypotheses. Neither was run in this round.
