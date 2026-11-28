# ALR V5 Report — Knowledge Runtime, Compiled Skills, Unified Calibration & Learning Lab

**Date**: 2026-11-28  
**Scope**: Persistent compiled skill store (§11), multi-skill OOD safety (§12), unified calibration parity (§15), Score regression (§14), Learning Lab MVP (§22), and flagship integration (§23).

---

## 1. Persistent Compiled Skill Architecture (§11)

Implementation:
- [`knowledge.rs`](file:///D:/herd/alr/crates/alr-models/src/knowledge.rs): Schema V2 (`tenant_id`, `artifact_type`, `feature_schema_version`, `model_revision`, `training_dataset_hash`, `validation_dataset_hash`, `risk_policy`, `revocation_state`, `artifact_sha256`, `sparse_student`) and strict recursive JSON allowlisting for teacher proposals.
- [`compiled_store.rs`](file:///D:/herd/alr/crates/alr-models/src/compiled_store.rs): `CompiledSkillStore` with atomic persistence (`write_json_atomic`), per-tenant directory isolation, explicit lifecycle (`Validated -> Active -> Rollback / Revoked`), SHA-256 tamper verification on load, JSONL audit log, and `MultiSkillExecutor` (`evaluate` + `evaluate_loaded`).

### Safety Guarantees Verified by Regression Tests
Test suite: [`v5_security_and_persistence_tests.rs`](file:///D:/herd/alr/crates/alr-models/tests/v5_security_and_persistence_tests.rs) (5/5 passing)

1. Teacher JSON proposals reject nested executable keys (`script`, `command`, inline `<script>`), unknown keys at any depth, oversized payloads (`> MAX_PROPOSAL_BYTES`), and capabilities outside the allowlist or caller ceiling.
2. Newly compiled skills start strictly in `validated` state and cannot become active without passing held-out validation gates and calling `activate()`.
3. On-disk SHA-256 modification, identity substitution (`tenant_id`, `skill_id`, `version`), or path traversal (`../`) raises an explicit verification error.
4. `rollback(version)` cleanly restores prior verified versions, and `revoke()` permanently prevents both loading and re-activating compromised skills.
5. `action_authorized` in `DecisionEnvelope` remains `false` across all six `RiskClass` variants regardless of confidence.

---

## 2. Multi-Skill Composition Safety on Banking77 + CLINC150 OOS (§12)

Runner: [`v5_intent_suite.rs`](file:///D:/herd/alr/crates/alr-cli/examples/v5_intent_suite.rs) (`multiskill`) | Audit: [`v5-multiskill-banking.json`](file:///D:/herd/alr/data/audit/v5/v5-multiskill-banking.json)

Seven high-risk Banking77 intents (`Refund_not_showing_up`, `cancel_transfer`, `card_payment_not_recognised`, `pending_transfer`, `extra_charge_on_statement`, `declined_card_payment`, `transaction_charged_twice`) were trained, validated on calibration splits, persisted to disk, reloaded from a fresh `CompiledSkillStore` handle, and challenged with:
- `176` in-scope target validation queries
- `1,396` near-topic Banking77 negatives (the remaining 70 banking intents)
- `50` CLINC150 out-of-scope queries

| Mode | Active Persisted Skills | In-Scope Target Acc | Coverage | Near-Topic FPR (`1,396` neg) | CLINC OOS FPR (`50` OOS) | Revocation Blocks Query | `action_authorized` Violations |
|---|---:|---:|---:|---:|---:|---|---|
| `closed_world_7way` | 7 / 7 | 95.45% (`168/176`) | 99.43% | **87.03%** (`1215/1396`) | **74.00%** (`37/50`) | Yes | 0 |
| **`background_aware_7way`** | 7 / 7 | **93.18%** (`164/176`) | 97.16% | **24.36%** (`340/1396`) | **26.00%** (`13/50`) | **Yes** | **0** |

**Key Lesson**: Closed-world 7-way softmax normalizes probabilities to sum to `1.0`, resulting in `87.0%` near-topic false acceptance on other banking requests. Training with an explicit `__background__` class reduces near-topic FPR by **`-62.67 percentage points`** and CLINC OOS FPR by **`-48.00 percentage points`** while keeping `93.18%` in-scope accuracy. Further lowering near-topic FPR requires combining calibrated margins with an OOD prototype distance floor in `MultiSkillExecutor`.

---

## 3. Unified Calibration Parity & External Evaluation (§15)

Implementation:
- [`decision_runtime.rs`](file:///D:/herd/alr/crates/alr-models/src/decision_runtime.rs): `UnifiedDecisionService` and `DecisionBudgetProfile` (`Minimal`, `Fast`, `Balanced`, `Accurate`, `Adaptive`).
- Unified callers: [`systemone.rs`](file:///D:/herd/alr/crates/alr-agent/src/systemone.rs), REST `/v1/systemone` ([`playground_server.rs`](file:///D:/herd/alr/crates/alr-cli/src/playground_server.rs)), MCP `alr.decide` ([`server.rs`](file:///D:/herd/alr/crates/alr-mcp/src/server.rs)), CLI `alr decide` ([`main.rs`](file:///D:/herd/alr/crates/alr-cli/src/main.rs)), and [`compiled_store.rs`](file:///D:/herd/alr/crates/alr-models/src/compiled_store.rs).

Test proof: [`v5_rest_mcp_parity_tests.rs`](file:///D:/herd/alr/tests/v5_rest_mcp_parity_tests.rs) (2/2 passing) confirms HTTP REST `/v1/systemone` and MCP JSON-RPC `alr.decide` produce identical predictions, probabilities, `CalibrationReport` metadata, `decision_confidence`, `calibrated_probability`, `decision_status`, and `action_authorized == false`, and tampered SHA-256 artifacts degrade cleanly to `calibration_status == "rejected"`.

### Held-Out External Calibration Results (`v5-calibration-eval.json`)

Fitted on dedicated `calibration` splits and evaluated strictly on held-out `validation` splits with 95% bootstrap confidence intervals (`400–500` resamples):

| Dataset / Classifier | Method | Fit / Val N | NLL (95% CI) | Brier | ECE (95% CI) | AURC | Cov @ 5% Risk | HC Errors (`>=0.80`) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| `banking77_sparse_student` | Raw Identity | 1464 / 1572 | 0.2351 `[0.200, 0.280]` | 0.0667 | 0.0381 `[0.030, 0.051]` | 0.0171 | 88.7% | 58 / 1362 |
| `banking77_sparse_student` | **Platt** | 1464 / 1572 | **0.2094** `[0.187, 0.237]` | **0.0637** | **0.0112** `[0.010, 0.027]` | 0.0171 | 88.7% | **28 / 1240** |
| `banking77_e5_linear` | Raw Identity | 1464 / 1572 | 0.4758 `[0.458, 0.494]` | 0.1545 | 0.2798 `[0.265, 0.293]` | 0.0168 | 89.8% | 1 / 425 |
| `banking77_e5_linear` | **Platt / Isotonic** | 1464 / 1572 | **0.2126** `[0.190, 0.239]` | **0.0633** | **0.0191** / **0.0168** | 0.0168 | 89.8% | 53/1323 / 45/1291 |
| `clinc150_sparse_student` | Raw Identity | 1500 / 1500 | 0.2201 `[0.179, 0.265]` | 0.0558 | 0.0372 `[0.028, 0.052]` | 0.0126 | 93.9% | 56 / 1360 |
| `clinc150_sparse_student` | **Temperature** | 1500 / 1500 | **0.1830** `[0.160, 0.208]` | **0.0541** | **0.0086** `[0.007, 0.024]` | 0.0126 | 93.9% | **34 / 1265** |
| `clinc150_e5_linear` | Raw Identity | 1500 / 1500 | 0.3434 `[0.327, 0.362]` | 0.1014 | 0.2324 `[0.222, 0.243]` | 0.0038 | 100.0% | 1 / 741 |
| `clinc150_e5_linear` | **Platt / Isotonic** | 1500 / 1500 | **0.1027** / **0.1011** | **0.0279** | **0.0108** / **0.0136** | 0.0038 | **100.0%** | 29/1422 / 18/1346 |
| `assin2_sparse_binary` | Raw Identity | 1002 / 500 | 0.4625 | 0.097 | 0.0854 | 0.0361 | 73.0% | 42 / 464 |
| `assin2_sparse_binary` | **Temperature** | 1002 / 500 | **0.288** | **0.087** | **0.024** | 0.0361 | 73.0% | **16 / 356** |

**Negative finding preserved**: `Beta` calibration catastrophically misfit L2-regularized classifier probabilities (`NLL = 1.766` on Banking77 sparse, `5.299` on Banking77 E5), and `Platt` spiked on `clinc150_sparse_student` (`NLL 1.943`) and `assin2_sparse_binary` (`NLL 5.803`) due to narrow logit range optimization. Held-out validation selection across `[Identity, Temperature, Platt, Isotonic, Beta]` catches these divergences before deployment.

---

## 4. Score Regression Guard (§14), Learning Lab MVP (§22) & Flagship Integration (§23)

- **Score regression** ([`v5_score_regression.rs`](file:///D:/herd/alr/crates/alr-models/tests/v5_score_regression.rs)): 3/3 passing (ordered rubric arrays `[0..3]`, `[0..2]` vs `[0..4]` cross-scale normalization, Spearman rank correlation `>= 0.85`, numeric delay boundary, and explicit error rejection for empty/unordered dict rubrics).
- **Learning Lab MVP** ([`learning_lab.rs`](file:///D:/herd/alr/crates/alr-cli/src/learning_lab.rs), UI `#view-learning_lab`, E2E test [`v5_learning_lab_tests.rs`](file:///D:/herd/alr/tests/v5_learning_lab_tests.rs)): verified live HTTP workflow (`baseline -> add-example -> train -> compile -> activate -> evaluate -> reload -> reset`) under isolated `learning-lab-demo` namespace with restart persistence verified.
- **Flagship & polyglot clients**: [`customer_support_intelligence.rs`](file:///D:/herd/alr/crates/alr-cli/examples/customer_support_intelligence.rs) (runs end-to-end on real Banking77 dev data: Prototype `94.9%` `167/176`, 7-intent sparse student trained in `829.5 ms`, 7 persisted skills reloaded achieving `93.2%` at `822 µs` p50, OOD abstention `true`, `action_authorized == false`) plus clients in [`examples/integrations/`](file:///D:/herd/alr/examples/integrations/).
