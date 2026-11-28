# V4 Final Report — Semantic Breakthrough, Local Intelligence and Knowledge Compilation

Revision: `5e8dc46` · Worktree snapshot: `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Date: 2026-11-27 · Engine: `alr-semantic-v4` · Toolchain: Rust 1.100.0, x86_64-pc-windows-msvc
Verification log: `data/audit/v4-test-run.log` (EXIT=0)

## 1. Headline

The semantic blocker is **resolved**: two multilingual ONNX models were acquired through a
pinned, hash-verified path and executed on CPU from Rust, with numerical equivalence to the
Python reference at ~3e-8. Production calibration is now applied in the serving path.

The semantic *results* are negative: on this catalog a real encoder scores 28.2% on Choice
against the lexical baseline's 53.0%, and NLI does not build an entailment engine that beats
rule-based negation. That is measured, diagnosed and kept.

## 2. Results against the V3 baseline

| Metric | V3 | V4 | Delta | Dataset | Evidence |
|---|---:|---:|---:|---|---|
| Workspace tests | 582 | **613** | +31 | workspace | `data/audit/v4-test-run.log` |
| Choice accuracy (lexical) | 53.0% | 53.0% | 0 | Kit dev (485) | `v4-choice-eval.json` |
| Choice accuracy (all-option semantic) | blocked | **28.2%** | measured | Kit dev (485) | same |
| Choice accuracy (hybrid, w=0.8) | — | **53.8%** dev / 52.9% val | +0.8 / −1.4 | dev 485 / val 70 | same |
| Choice log loss | 6.91 (2-decimal V3 rounding) | **2.06** lexical (unrounded f64) / **1.25** hybrid / 4.96 NLI rerank | metric-formula delta | Kit dev | `v4_choice.rs` |
| Lexical candidate recall@1 / @3 | not measured | **51.1% / 83.7%** | new | Kit (724) | same |
| Noul affirmative precision | 47.9% | **47.3%** dev / 36.4% val (cascade) | −0.6 | dev 416 / val 68 | `v4-noul-nli.json` |
| Noul coverage (with NLI escalation) | 77.9% (324/416, full inputs) | **86.3%** dev vs 76.2% (317/416, `v4_noul` omitted `proposition`/`criteria`) | formula/input delta | same | same |
| Validation calibrated ECE | 14.7% | 14.7% (artifact unchanged) | 0 | validation | `models/calibration/` |
| Historical holdout ECE | 13.2% | 13.2% (not re-run) | 0 | historical | V3 artifact |
| Production calibration | missing | **integrated** | new | `/v1/systemone` | `v4-api-calibration.json` |
| Model artifacts verified | blocked | **2 (+1 reference)** | new | models/semantic | `alr models verify` |
| Entity-independent learning | failing | **7 tests green** | fixed | synthetic | `tests/v4_entity_learning.rs` |
| Transfer FPR | 50% | 50% (not re-run) | 0 | synthetic | `retention-and-transfer.md` |
| Sealed partition | untouched | **spent by mistake** (19/60 checks) | incident | Kit sealed | `v4-independent-evaluation.md` §3.1 |
| Independent accuracy | not established | **not established** | 0 | — | `v4-independent-evaluation.md` |
| Deterministic fast path | 2 µs | **unchanged** (not re-measured) | 0 | Snake | V3 artifact |
| Semantic inference latency | blocked | **~20.4 ms/text** encode, **39.2 ms** NLI | new | local CPU | `v4-security-and-performance.md` |
| HTTP `/v1/systemone` with calibration | 0.43 ms (no calibration) | **1.21 ms p50** | +0.78 ms | 300 req | `v4-api-calibration.json` |

Targets that were **not** met: Choice ≥65%, Noul affirmative precision ≥75%, ECE ≤10%,
independent accuracy/coverage, transfer FPR ≤20%. They are not claimed.

## 3. What was built

| Component | Status | Where |
|---|---|---|
| Model manifest + store (pinned revision, SHA-256, license, pooling, labels) | implemented, validated | `crates/alr-semantic/src/{manifest,store}.rs` |
| `alr models list/inspect/verify/download/import/remove` | implemented, validated | `crates/alr-cli/src/main.rs` |
| CPU ONNX encoder (e5-small) + NLI (MiniLMv2-L6) | implemented, validated | `crates/alr-semantic/src/{encoder,entailment}.rs` |
| Numerical equivalence vs Python reference | validated (3e-8 / 7e-8) | `scripts/verify_semantic_reference.py` |
| Query-text extraction from JSON states | implemented, validated (4 tests) | `crates/alr-semantic/src/text.rs` |
| Calibration at the decision boundary | implemented, validated | `crates/alr-models/src/decision_runtime.rs` |
| Calibration in `/v1/systemone` | implemented, validated | `crates/alr-agent/src/systemone.rs`, `playground_server.rs` |
| Entity-independent features | implemented, validated | `crates/alr-models/src/learner.rs` |
| Knowledge compiler slice | implemented, partially validated | `crates/alr-models/src/knowledge.rs` |
| Security regressions | validated (10 tests) | `tests/v4_security_and_semantics.rs` |
| Choice/Noul experiment binaries | implemented, validated (negative) | `crates/alr-cli/examples/v4_*.rs` |

## 4. The central diagnosis

Two independent attempts to make the semantic layer beat the lexical one failed, and the
reason is visible in the data rather than inferred:

1. Lexical Recall@1 is 51.1% while accuracy is 53.0% — the lexical engine is essentially
   already finding the right option, and descriptions quote the vocabulary the test uses.
2. Segment-level re-scoring (max/top-3 over description clauses) did not help (28.0% / 28.4%),
   so it is not a pooling artefact.
3. Adding the option *name* to the text moved accuracy 28.2% → 30.1%, confirming the residual
   signal is lexical.
4. NLI separation on Noul is AUC 0.603 (6-layer) and 0.532 (12-layer mDeBERTa), so a bigger
   model does not rescue the formulation.

Conclusion: on a catalog whose option descriptions are written from the same examples as the
tests, semantic similarity has no headroom. Proving otherwise requires the independent corpus
that this round could not import.

## 5. Honest limitations

* **No independent evaluation.** Every number is Kit-JEV. The sealed partition was executed
  once by mistake (19 of its 60 checks, no tuning used it) and is therefore spent — see
  `v4-independent-evaluation.md` §3.1. A new sealed partition is required for a final claim.
* **Unmet targets.** Choice ≥65%, Noul ≥75% affirmative precision and ECE ≤10% are all open.
* **Learning Lab MVP and distribution were not implemented.** They were ranked below the
  semantic and calibration work and below the security regressions.
* **Support benchmark has no before/after.** Entity masking changed feature extraction; the
  benchmark was re-run (95.8% holdout resolution) but no pre-change artifact exists, so
  non-regression is not demonstrated, only the current value.
* **No multi-seed retention study**, no drift, no learning-curve sweep against a static
  encoder.
* **`cargo audit`/`cargo deny`** are still unavailable in this environment.
* **Artifacts and weights**: model weights (~932 MB) are on disk, ignored by Git, and must be
  installed explicitly. `ort` downloads ONNX Runtime binaries at build time.

## 6. Verification actually run

```text
cargo fmt --all -- --check                                      ok
cargo clippy --workspace --all-targets --all-features -D warnings ok
cargo test --workspace --no-fail-fast                            613 passed, 0 failed (EXIT=0)
alr models verify                                               2 models, 10 files, all ok
python scripts/verify_semantic_reference.py                     embeddings 3e-8, NLI 7e-8, labels agree
cargo run -p alr-cli --release --example v4_choice              724 checks, negative result
cargo run -p alr-cli --release --example v4_noul                596 checks, coverage-only gain
alr support benchmark --tickets 5000                            95.8% holdout resolution
POST /v1/systemone (300 req, calibration on)                    p50 1.21 ms, status "calibrated"
```

## 7. What the next round should do

1. Import Banking77 (CC-BY-4.0, revision `1846984…`) and re-run the same three-way comparison —
   lexical vs static encoder vs ALR-with-learning — at matched coverage. That is the only way
   to know whether the negative result is a property of this catalog or of the method.
2. Build a fresh sealed partition (v2's is spent, §5) and spend it once, on a frozen candidate.
3. Build the pt-BR NLI set with independent reviewers before making any further NLI claims.
4. Only then consider the Learning Lab and the distribution pipeline.
