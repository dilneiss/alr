# V3 — Calibration

Snapshot: `ac76463` + worktree · engine `alr-semantic-v3`
Code: `crates/alr-models/src/calibration.rs` · Artifacts: `models/calibration/`
Raw: `data/audit/v3-{dev,validation,historical-holdout}.json`

## 1. What was built

A versioned calibration layer with five candidate methods (temperature, Platt,
beta, isotonic, multiclass temperature), fitted on the **calibration** partition
and selected on the **validation** partition. Selection, not in-sample fit, chooses
the method: in-sample ECE always favours isotonic, which is exactly how calibrators
get overfitted.

Artifacts record method, parameters, dataset hash, engine version, fit/validation
example counts, metrics before/after and limitations. `check_compatible()` refuses
an artifact whose `engine_version` differs from the running engine, and the runner
verifies the artifact SHA-256 before applying it.

## 2. Selection result

| Primitive | Fitted examples | Validation examples | Selected method |
| :--- | ---: | ---: | :--- |
| `noul` | 81 | 61 | temperature |
| `choice` | 134 | 70 | temperature |
| `score` | 14 | 6 | identity (too few examples) |

`score` has 14 decided examples in the calibration partition — below the
`MIN_FIT_EXAMPLES = 50` floor — so it correctly declines to fit rather than fitting
noise. Score confidence therefore remains uncalibrated and is labelled as such.

## 3. Does it work?

Validation partition (selection data, so optimistic but not in-sample):

| Primitive | ECE before | ECE after | Brier before | Brier after | NLL before | NLL after | Errors ≥0.80 |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| `noul` | 16.9% | **11.1%** | 0.300 | 0.252 | 0.845 | **0.697** | 14 → **0** |
| `choice` | 26.6% | **17.2%** | 0.260 | 0.227 | 0.796 | **0.645** | 8 → **0** |
| `score` | 16.6% | 16.6% | 0.029 | 0.029 | 0.182 | 0.182 | 0 → 0 |

Held-out partitions (calibrator never saw them):

| Partition | ECE raw | ECE calibrated | Errors at ≥0.80 | Conditional error rate at ≥0.80 |
| :--- | ---: | ---: | :--- | :--- |
| dev (967) | 22.6% | **11.5%** | 205/547 → 44/169 | 37.5% → **26.0%** |
| validation (144) | 17.7% | **14.7%** | 22/71 → 2/17 | 31.0% → **11.8%** |
| historical holdout (464) | 18.6% | **13.2%** | 79/236 → 14/76 | 33.5% → **18.4%** |

Accuracy and coverage are byte-identical before and after by construction, and the
runner errors out if they are not. Calibration changed reliability, not the
classifier.

## 4. Targets

| Target | Result |
| :--- | :--- |
| ECE below 10% | **not met** (11.5% dev, 14.7% validation, 13.2% holdout) |
| Reduce high-confidence errors | **met** in conditional rate as well as count |
| Preserve coverage at equal risk | met (coverage unchanged; AURC improved 0.357→0.348 dev) |
| Versioned artifacts | met |

The residual 11–15% ECE is systematic, not noise: temperature scaling is a single
monotone map and cannot fix a score whose meaning changes by primitive, domain and
question phrasing. The next candidates are per-domain temperature and isotonic once
the calibration partition is large enough (it currently has 260 checks).

## 5. What calibration does not do

- It does not make a 0.9 answer right 90% of the time in every domain; the
  aggregate holds, the per-domain does not.
- It does not rescue Choice: after calibration, `choice` ECE is 17.2%, still worse
  than raw `noul`. A classifier that is 53% accurate cannot be calibrated into a
  trustworthy one.
- The artifacts were fitted on pt-BR Kit checks only. Applying them to another
  language or to the learning benchmark would be an unvalidated transfer and is not
  done anywhere in the runtime.
