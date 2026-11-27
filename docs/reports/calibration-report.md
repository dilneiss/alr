# Calibration Report

Date: 2026-11-27 · Source: `data/audit/kit-all-final.json`
Metric implementation: `crates/alr-models/src/cognitive.rs` (unit-tested).

## 1. What is measured

For every decided check the harness records the confidence of the answer that was
actually given and whether it was correct:

- `Noul`: `max(p, 1-p)`
- `Choice`: the probability of the selected option
- `Score`: the probability of the winning rubric level

Abstentions are excluded: an abstention makes no probabilistic claim, so including
it would flatter the calibration.

Reported: expected calibration error (ECE, 10 equal-width bins), reliability
diagram, Brier score and log loss per primitive, risk-coverage curve and its area
(AURC), plus the count of errors made at confidence ≥ 0.80.

## 2. Reliability diagram (all 1,287 decided checks)

| Confidence bin | n | Mean confidence | Accuracy | Gap |
| :--- | ---: | ---: | ---: | ---: |
| 0.5–0.6 | 249 | 0.502 | 41.4% | −8.8 pp |
| 0.6–0.7 | 214 | 0.651 | 65.4% | +0.3 pp |
| 0.7–0.8 | 45 | 0.752 | 35.6% | −39.6 pp |
| 0.8–0.9 | 335 | 0.850 | 57.6% | −27.4 pp |
| 0.9–1.0 | 444 | 0.971 | 68.0% | −29.1 pp |

**ECE = 20.2%.** The engine is systematically overconfident above 0.7. A `0.97`
answer is right 68% of the time, not 97%.

| Aggregate | Value |
| :--- | ---: |
| Errors at confidence ≥ 0.80 | **284 / 783** (36.3%) |
| AURC (all decided) | 0.350 |
| `Choice` Brier | 0.155 |
| `Noul` Brier | 0.310 |
| `Noul` log loss | 0.99 |
| `Score` MAE | 1.33 levels |
| `Score` Spearman ρ | 0.16 |

## 3. Before vs after, on the frozen holdout

| Metric | Baseline | Final |
| :--- | ---: | ---: |
| ECE | **14.1%** | **18.6%** |
| AURC | 0.326 | 0.331 |
| Errors at confidence ≥ 0.80 | 41 / 127 | 78 / 235 |

Calibration got **worse**. That is expected and is reported as a regression, not a
trade-off to celebrate: the new `Noul` decisions are concentrated at high
confidence (`0.83–0.95` from the evidence weights) while being right roughly 59%
of the time. The old engine abstained in those cases, which is trivially
“calibrated” and useless.

## 4. What was not done

- **No temperature/Platt/isotonic fitting.** Fitting a calibrator on `dev` and
  reporting it on `holdout` is the correct next step, but it needs a versioned
  calibration artifact and an explicit decision about where it is applied
  (engine vs. response post-processing). Shipping an unfitted mapping would be
  worse than shipping none.
- **No conformal prediction.** The runtime has no exchangeability guarantee across
  apps, and the sample per app is too small.
- **No per-domain calibration.** Categories with fewer than 30 decided checks
  cannot support it.

## 5. Consequence for the runtime

The API contract is unchanged: `noul` remains a probability and exactly `0.5`
remains abstention. But the documentation must not present `confidence` as a
posterior. Until a fitted calibrator exists, consumers should treat confidence as
an *evidence score* and use their own risk policy (the approval gateway, a
threshold per action class, or a teacher escalation) for irreversible actions.

The honest summary: **accuracy on decided 59.4%, ECE 18.6%, and the highest
confidence bucket is the least trustworthy relative to its claim.**
