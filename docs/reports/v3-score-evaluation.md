# V3 — Score Evaluation

Raw: `data/audit/v3-{dev,validation,historical-holdout}.json`
Snapshot `ac76463` + worktree · engine `alr-semantic-v3`

## 1. The apparent contradiction, resolved

The previous round reported 84.8% agreement on Score together with MAE 1.33 and
Spearman 0.16. Those numbers were inconsistent, and the reason was a bug, not a
subtle statistical property:

`primitive_metrics` read the expected Score with `expected.as_f64()`. When the
answer key is a list of acceptable levels, that returns `None`, and the code fell
back to `0.0`. Every array-valued check was therefore scored as an error of the
full predicted level. Fixing it (`acceptable_numbers`, nearest acceptable level):

| Dev (n=66) | Buggy | Fixed |
| :--- | ---: | ---: |
| MAE | 1.327 | **0.797** |
| RMSE | — | 0.954 |
| Bias | — | **+0.438** |
| Spearman | 0.165 | **0.233** |

Correctness itself was never affected: `compare()` already handled arrays. Only the
continuous metrics were wrong.

## 2. Current state

| Partition | Checks | Correct | Accuracy | MAE | Bias |
| :--- | ---: | ---: | ---: | ---: | ---: |
| dev | 66 | 53 | 80.3% | 0.797 | +0.438 |
| validation | 6 | 6 | 100% | 0.863 | +0.283 |
| historical holdout | 26 | 25 | 96.2% | 0.917 | +0.203 |

## 3. What "80.3% correct" actually means

On dev, of 66 decided answers:

- **0** predictions equal the expected level exactly;
- 51 are within one level (the tolerance that defines "correct");
- 15 miss by more than one level (max error 2.89).

The engine returns a continuous expected value (0.41, 1.05, 1.59…) from a rubric
over evidence weights, while the answer key is integer levels 0–3. So every answer
is a near miss by construction, and the ±1 tolerance does most of the work. The
positive bias (+0.44) means it systematically overestimates severity.

This is not a scoring success story. It is "usually within one level, never exact,
biased high". Reporting only the 80.3% would hide all of it.

## 4. Ordinal quality

Spearman is 0.23 on dev and 0.37 on the holdout: weak but positive rank
correlation, computed now over the corrected pairs. With 66 checks the confidence
interval is wide and no monotonicity guarantee is claimed beyond the unit test
`test_score_is_monotonic_under_stronger_evidence`, which only checks that adding
evidence does not lower the score for one synthetic pair.

## 5. Not done

- Ordinal regression / calibrated level prediction: not implemented.
- Numeric extraction from free text (percentages, ranges, units) is still
  dictionary-based; `score_numeric_reasoning` accounts for 9 of 13 Score errors on
  dev.
- Calibration for Score: identity, because the calibration partition has only 14
  decided Score checks, below the 50-example floor. Its confidence (ECE 16.6%) is
  therefore **uncalibrated on purpose** and documented as such.

## 6. Next experiment

Hypothesis: *snapping the continuous estimate to the nearest allowed level improves
exact agreement while leaving ±1 agreement unchanged.*

- Primary: exact agreement on dev.
- Protection: ±1 agreement not lower, MAE not higher, monotonicity preserved.
- Cost: zero latency, no model.

This is cheap, deterministic, and the most defensible next step for this primitive.
It was not applied in this round because it changes the wire value and the contract
tests assert the current continuous behaviour; that change needs its own review.
