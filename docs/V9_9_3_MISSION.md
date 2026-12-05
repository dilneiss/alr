# V9.9.3 mission: outcome-based qualification

**Status: IN_PROGRESS; scientific promotion is prohibited until all 32 mandatory gates pass.**
Reference source: `b9293bfe54bd65287b550a18d3133a97474ae6fe` on `main`. A pre-existing, uncommitted JSON-output change in `crates/alr-serving/examples/v9_8_full_eval.rs` is part of the working baseline, not evidence of a successful evaluation.

## Goal and boundary

Learn once; decide locally. Repair scientific measurement before changing model selection, training, calibration or policy. Keep V9.8 and V9.9.2 frozen artifacts immutable. The production runtime remains native Rust, CPU-only and minimal-profile ONNX-free. CUDA is allowed only for offline development. No V10 work, threshold changes, gold relabeling, protected-set tuning, paid infrastructure or unapproved external teacher calls.

This document is the execution plan and resumable mission checkpoint. The immutable thresholds and metric definitions belong to `data/audit/v9/v9.9.3/acceptance-contract.json`; individual objective states belong to `mission-state.json`; append-only experiments belong to `experiment-ledger.jsonl`. `scripts/verify_v9_9_3_acceptance.py` independently recomputes every gate from provenance-bound raw outcomes. Neither a report nor process exit code can turn an absent or failed metric into a pass.

## Verified historical baseline, not V9.9.3 qualification

The checked-in V9.9.2 `five-seed-full-eval.json` contains textual summaries, not complete per-item evidence. Seed 22 is the historical locked candidate, SHA-256 `8a797d218c46b7879817ed5e1dbc5688a091bba0898cbf01ef69fb9ff0c41b8b`. This is **not** a newly qualified V9.9.3 candidate. The source file digest is `038a51e15c30ab5cc49a0ef932f443a4941f4edf6f6cce5dc50877a2e85cb569`.

| Historical seed-22 measure | Value | Mandatory threshold |
| --- | ---: | ---: |
| Banking77 Top-1 / correct resolution | 72.67% / 20.67% | correct resolution ≥72% |
| CLINC150 Top-1 / correct resolution | 54.00% / 9.67% | Top-1 ≥65% |
| Unseen transfer Top-1 / correct resolution | 64.58% / 12.50% | correct resolution ≥72% |
| Banking77 missing FAR / selective accuracy | 9.00% / 87.32% | ≤8% / ≥90% |
| Score accepted exact / coverage / ECE | 66.67% / 80.87% / 14.66% | ≥65% / ≥80% / ≤8% |

Across seeds 22, 23, 37, 51 and 71, **sample** correct-resolution standard deviations are Banking77 9.5180 pp, CLINC150 2.2425 pp and unseen transfer 6.4888 pp; the mandatory maximum is 9.5180 pp (threshold ≤4 pp). Population standard deviations (8.5132, 2.0057, 5.8038 pp) are only diagnostic. The historical file does not qualify forgetting or restart parity for these candidates. The previous Decisions independent-authored set has 3 scenarios/12 questions, answer accuracy 50% and citation polarity 10/23 (43.48%); its provenance does not establish independent human review or the requested ≥300 reviewed questions. No V9.9.3 gate inherits a pass from these reports.

The reference V9.8 frozen candidate and V9.9.1 reruns are separate historical baselines: `data/audit/v9/v9.8-promotion-verdict.json` and `data/audit/v9/v9.9.1/promotion-verdict.json`. Their 8/13 outcomes cannot authorize seed 22 or a new candidate. Metric definitions are in `data/audit/v9/v9.9-metric-definitions.json`: Top-1, correct resolution, coverage, selective accuracy and missing-candidate FAR are not interchangeable.

## Execution batches

1. **P0 measurement repair.** Reconcile the actual Decisions inventory (48 scenarios, 240 questions), validate exact gold answers and every citation identity/polarity, and bind a governed Decisions request to the loaded candidate digest. Extend `v9_8_full_eval.rs --eval-model` to fail on missing candidates and emit raw outcomes, denominators, corpus digests, executable/source/configuration identity and rejection reasons. Parse ALRSR1 tensors rather than comparing byte offsets. Implement mutation-tested fail-closed acceptance verification. Capture all unmeasured gates as null.
2. **Baseline and ceilings.** Evaluate the same registered operating point for all quality and reliability gates. Compute ranking Top-1, Recall@3/5/10, oracle reranking, perfect-acceptance ceiling and FAR-constrained ceiling from per-item outcomes; separately attribute wrong ranking, rejected correct candidate, accepted wrong candidate, structural and calibration failures. No protected final evaluation is used to select policy.
3. **Scientific optimization.** Use the largest recoverable failure category to choose one hypothesis at a time: listwise/hard negatives and absolute applicability first, then a stronger contextual representation if ranking ceiling remains below target. Measure calibration instability using designated calibration/policy splits, not evaluation labels. Investigate learned support/contradiction/neutrality and compositional Choice/Score only with an independent improvement measurement. After three comparable failures, pivot architecture rather than re-run hyperparameters blindly.
4. **Qualification.** Freeze model, policy and dataset identities before untouched evaluation. Train at least five candidates under one registered strategy, measure all 13 original scientific, nine reliability and ten Decisions gates at compatible operating points, run sequential forgetting and full decision-stream restart parity, then run engineering/security/CPU-only/CI checks. A genuinely independent human-reviewed Decisions corpus of at least 300 questions is required for the requested independent qualification; agent-authored labels cannot be relabeled human-reviewed.
5. **Release and reporting.** Only a zero exit from the acceptance verifier on complete raw evidence permits scientific promotion. Engineering pre-release eligibility is separate. Reports and the evolution tracker describe observed evidence, failures and exact identities; they never fill missing metrics from historical success flags. README changes require a verified new capability.

## Work boundaries and verification

| Owner | Files | Verification |
| --- | --- | --- |
| Acceptance and objective state | `scripts/verify_v9_9_3_acceptance.py`, `data/audit/v9/v9.9.3/*`, focused verifier tests | Mutation tests for invented pass, missing counts, wrong SHA, threshold edits, stale model, absent files, missing regressions; verifier must exit nonzero until complete |
| Canonical evaluator | `crates/alr-serving/examples/v9_8_full_eval.rs` | Scoped example compilation; evaluator output identities and per-item checks, missing-candidate hard failure |
| Decisions evaluation | `scripts/v9_9_2_eval_decisions.py`, focused tests | Manifest inventory, exact answer and citation comparison, candidate binding; never treat empty results as success |
| Tensor verification | `scripts/v9_9_2_verify_weights.py`, focused tests | Named tensor/scale comparison with metadata-shift counterexample |
| Runtime intelligence | `crates/alr-models/src/{semantic_v95,semantic_compiler,noul_v93,noul_evidence,dynamic_choice,dynamic_score,decisions}.rs`, governed serving/CLI callers only when justified | Focused model/serving tests, benchmark raw outcomes and CPU parity |

The evaluated binary, actual process return code, candidate/base digest, source snapshot, calibration/policy version, dataset digests and sample denominators must travel together. No permissive zero defaults. Content-addressed caches can be replayed only when model/policy/dataset/metric identity matches. Run focused checks during development, and the mandatory full format, check, Clippy, workspace test and minimal-profile/release/security matrix only for final qualification. Serialized Cargo builds avoid target lock contention. GPU training, CPU dataset work and independent analysis may overlap within RAM/VRAM/thermal limits. No shared cache deletion.

## Current blockers and next step

The historical seed-22 Top-1 ranking makes G03 unreachable through acceptance tuning alone: perfect acceptance cannot exceed 64.58% unseen transfer versus its 72% target. Banking77 Top-1 is 72.67%, only narrowly above G01's 72% target, while actual correct resolution is 20.67%; CLINC150 Top-1 is 54.00%, below G02's 65% target. No new candidate is qualified. The next step is to run the provenance-bound per-example evaluator, measure ranking and rejection ceilings, and use the results to select a training hypothesis. Independent human review remains unavailable; independent qualification is BLOCKED and agent-generated labels must not be called independently reviewed.

## Self-audit rule

Before any ACCEPTED status, check every G/R/D gate, actual artifact usage, freeze-before-holdout order, full engineering checks, CPU-only dependencies, reproducible manifests and measured privacy-safe telemetry. Any negative or unmeasured answer leaves the mission INCOMPLETE or BLOCKED. A failed experiment is a ledger entry and a new hypothesis, not a completion state.
