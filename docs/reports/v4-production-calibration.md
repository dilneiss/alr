# V4 Production Calibration Integration

Revision `5e8dc46f2a2b` · Snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Calibration manifest sha256 `cc84420154b68a5e3d3dd63eb4cb1c3f125e75db5f5b4dc95e45ef620d8e1253`
Dataset sha256 `efce977ca9e87d68758a62f3de4dde5f93424c1d6ef46bc6cb308962cfb6043d`

Status: **implemented** and **validated** for the lexical path. The semantic strategies of
this round have no calibrator and are reported as uncalibrated by design.

## 1. What changed

V3 fitted calibration artifacts but applied them only inside the benchmark runner. The
serving path now applies them too, and every answer says which number it used:

```text
raw_model_output          the engine's answer, untouched
raw_evidence_score        uncalibrated score
calibrated_probability    after the versioned calibrator (null when none applied)
decision_confidence       the number a policy may compare to a threshold
decision_status           confident | review | abstain
decision_strategy         lexical | semantic | hybrid | nli_rerank
risk_class                informational .. irreversible
calibration_version       "<created>@<manifest sha256[:12]>" or "none"
calibration_status        calibrated | uncalibrated | rejected
action_authorized         always false
authorization_required    deterministic policy / human approval for high risk
```

The field is additive (`Option`, skipped when absent), so clients that never configured
calibration see byte-identical responses to V3.

## 2. Load-time validation

`CalibrationRuntime::load` rejects an artifact set when:

* the manifest schema is unsupported;
* the running engine is neither `engine_version` nor listed in `compatible_engines`;
* a file's SHA-256 does not match the manifest entry;
* the calibrator is not monotone on a 1000-point sweep (a stronger score could otherwise
  become less likely).

A rejection is not fatal: the runtime serves `calibration_status = rejected` and the raw
score, which is the honest degradation. The V3 artifacts declare
`compatible_engines = ["alr-semantic-v3", "alr-semantic-v4"]` because this round did not
change the lexical decision path — `choice_scores` is the same code the artifacts were fitted
on (see `v4-semantic-ablation.md`, row A: 53.0% dev, identical to V3).

## 3. Observed behaviour

Live request against `POST /v1/systemone` (`ALR_API_KEY` set, calibration artifacts present):

```json
{
  "version": "2026-11-27@cc84420154b6",
  "status": "calibrated",
  "engine": "alr-systemone-native-v1",
  "artifacts": ["noul=temperature(81 fit/61 val)",
                "choice=temperature(134 fit/70 val)",
                "score=identity(14 fit/6 val)"],
  "answers": {
    "q1": {
      "raw_evidence_score": 0.0,
      "calibrated_probability": 0.3333333333333333,
      "decision_confidence": 0.3333333333333333,
      "decision_status": "abstain",
      "decision_strategy": "lexical",
      "risk_class": "informational",
      "calibration_status": "calibrated",
      "action_authorized": false
    }
  }
}
```

The response is the raw engine answer plus a calibration envelope; the answer itself is
unchanged.

## 4. Effect on reliability (fitted in V3, unchanged here)

| Primitive | ECE before | ECE after | Brier before | Brier after | fit / validated |
|---|---:|---:|---:|---:|---:|
| noul (validation) | 16.9% | **11.1%** | 0.300 | 0.252 | 81 / 61 |
| choice (validation) | 26.6% | **17.2%** | 0.260 | 0.227 | 134 / 70 |
| score (validation) | 16.6% | 16.6% | 0.029 | 0.029 | 14 / 6 |

High-confidence errors (confidence ≥ 0.9) fell from 14 to 0 (noul) and 8 to 0 (choice) on
the validation partition. This is a *reliability* improvement only: accuracy and coverage
are bit-identical, and the runner aborts if they are not.

## 5. Multiclass audit

Choice log loss remains high (1.25 for the hybrid path, 2.06 raw lexical on dev) because the
lexical engine's raw distribution is nearly uniform — it produces scores, not calibrated
class probabilities. Multiclass temperature scaling is applied through
`Calibrator::apply_distribution`, which renormalizes and preserves the argmax; the test suite
checks monotonicity and the runner checks that the predicted label never changes. The
remaining log loss is a property of the underlying scores, not a bug in the transform.

`score` keeps `identity` on purpose: 14 fit examples are below `MIN_FIT_EXAMPLES = 50`, and
no calibrator improved ordinal error. Applying one anyway would invent precision.

## 6. Cost

`POST /v1/systemone`, 300 sequential requests against a local release build including the
calibration envelope: **p50 1.21 ms, p95 13.80 ms, p99 21.56 ms** (client and HTTP overhead
included). Envelope construction is map lookups on pre-loaded calibrators; it is not the
dominant cost.

## 7. Tests

* `crates/alr-models/src/decision_runtime.rs` — 5 unit tests: artifact applied and versioned;
  incompatible engine rejected; corrupted artifact rejected; high-risk classes require
  deterministic authorization; missing calibrator reported as uncalibrated.
* `tests/v4_security_and_semantics.rs` — corrupt calibration artifact cannot serve calibrated
  answers; high confidence never authorizes an irreversible action.

## 8. Limitations

* Calibrators are per primitive, not per model or per language; with 134 fit examples for
  choice, splitting further would starve the fit.
* The semantic strategies are not calibrated. Their reported ECE is therefore descriptive,
  not a reliability guarantee.
* Calibration is applied in the REST/SystemOne path; the MCP server returns the underlying
  decision without the envelope. Wiring it there is mechanical but was not done.
