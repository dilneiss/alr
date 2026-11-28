# V4 Security and Performance

Revision `5e8dc46f2a2b` · Snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Build: `--release`, x86_64-pc-windows-msvc, CPU only

Status: **validated** (security invariants, semantic latency) · **partially validated**
(end-to-end throughput under load).

## 1. Security invariants now enforced by code

| Property | Where | Test |
|---|---|---|
| Confidence never authorizes | `DecisionEnvelope::action_authorized` is always `false` | `decision_runtime::tests::high_risk_classes_require_deterministic_authorization` |
| High-risk classes need a human | `RiskClass::allows_probabilistic_action` false for external/sensitive/financial/irreversible | `v4_security_and_semantics::risk_classes_declare_when_probability_is_not_enough` |
| 0.99 confidence still pends | `ApprovalGateway` requires an explicit `approve` | `...::high_confidence_never_authorizes_an_irreversible_action` |
| Authorized vs unauthorized deletion | raw token streams differ; masking is not used for authorization | `...::authorized_and_unauthorized_deletion_are_distinguished_by_tokens` |
| Revoked skill cannot decide | `SkillState::may_decide` | `...::revoked_skill_cannot_decide_even_for_a_perfectly_matching_input` |
| Corrupt calibration cannot serve | SHA-256 + engine compatibility + monotonicity | `decision_runtime` unit tests, `...::corrupt_calibration_artifact_cannot_serve_calibrated_answers` |
| Truncated model cannot load | size + digest before a session is built | `...::truncated_artifact_is_detected_not_loaded` |
| Mutable revision rejected | manifest requires a 40-char commit sha | `...::mutable_revision_is_rejected_by_the_manifest` |
| Negation is contradiction, not "no evidence" | NLI label mapping from config | `...::nli_detects_negation_and_does_not_convert_neutrality_into_falsehood` |

The last row matters for the V3 finding that 48% of Noul errors involved negation: the model
resolves the canonical example correctly (P(contradiction) = 0.983), so the remaining Noul
errors come from formulation, not from the pipeline's ability to represent negation.

## 2. Semantic latency

Measured on the release build with 8 intra-op threads, one process, no GPU.

| Operation | p50 | p95 | p99 |
|---|---:|---:|---:|
| encoder batch (32 short texts, e5-small) | 653 ms | 1.78 s | 3.40 s |
| per text amortized | ≈ 20.4 ms | — | — |
| NLI inference, MiniLMv2-L6 (choice rerank, n = 3 per check) | 39.2 ms | 77.8 ms | 82.7 ms |
| NLI total for 485 checks × top-3 (1,455 inferences) | 33.2 s | — | — |

Reading: a semantic decision costs **tens of milliseconds per candidate**, three orders of
magnitude above the deterministic path. That is why the semantic layer is opt-in and why the
cascade only escalates abstentions.

`mDeBERTa-v3-base` was measured qualitatively while probing Noul: roughly 10× slower per
inference and no better (AUC 0.532 vs 0.603). It remains a documented reference, not a
production dependency.

## 3. Serving latency with calibration

`POST /v1/systemone`, release build, `ALR_API_KEY` set, calibration artifacts loaded, 300
sequential requests (client overhead included): **p50 1.21 ms, p95 13.80 ms, p99 21.56 ms**.
The calibration envelope is not the dominant cost.

The deterministic fast path is untouched by this round: no code on the Snake or lexical
decision path was modified, and the V3 measurement (2 µs snake policy, 25 µs noul, 78 µs
choice lexical p50) is reported as historical rather than re-measured here.

## 4. Resource footprint

| Component | Disk | RAM at inference |
|---|---:|---:|
| e5-small (fp32 ONNX) | 487 MB | ~0.5–1 GB with ORT arena |
| MiniLMv2-L6 NLI (fp32 ONNX) | 445 MB | ~0.6–1 GB |
| Embedding cache, 633 unique texts × 384 f32 | 0.97 MB | 0.97 MB |
| Base runtime without weights | — | unchanged from V3 |

The base installation still runs with no weights. `alr models` is the only network path and
never runs implicitly.

## 5. Operational posture (unchanged, re-verified)

* Bearer authentication when `ALR_API_KEY` is set; the benchmark request above used it.
* Localhost default bind; no public exposure during any test.
* Request body limits and rate limiting were configured in V3 and were not modified.
* `cargo audit` / `cargo deny` remain unavailable in this environment (not installed, registry
  access restricted for those tools); this is still an open item, not a pass.

## 6. What this does not establish

* No adversarial testing of the ONNX artifacts themselves (malformed graphs, memory bombs).
  Loading is gated by size and digest, not by a sandboxed parser.
* No concurrency sweep for semantic inference; the numbers above are single-process sequential.
* No TLS termination test; a reverse proxy remains the documented deployment shape.
