# Learning Evaluation

Date: 2026-11-27

## 1. Status

The repository contains the mechanisms required for autonomous learning: Q-learning with experience
replay, skill registry/versioning, regression runner, policy conflict engine, idempotency store,
loop detector and LLM-call budget. The workspace tests exercise many of these components.

This audit did **not** produce a new before/after learning benchmark with a teacher. Therefore it
does not claim a reduction in teacher calls, a cost saving, or generalization to unseen tasks.

## 2. What is implemented (verified by existing tests/code)

- Q-table update and replay buffers (`alr-learning`).
- Skill lifecycle, versioning and rollback (`alr-agent`).
- Skill regression runner and policy conflict engine.
- Teacher abstraction with mock and OpenAI-compatible implementations.
- Persistent checkpoints and crash recovery (`alr-connectors`).
- Approval gateway for risky actions.
- Tenant-scoped memory and trust-boundary enforcement.

## 3. What is missing for the requested learning proof

A valid demonstration must contain all of the following, with a frozen split:

1. Baseline accuracy, coverage and teacher-call count on a held-out set.
2. A training phase that may consult the teacher only on low-confidence/novel states.
3. Validation of every proposed rule/skill before promotion.
4. A post-training evaluation on **unseen** examples, not the training examples.
5. Teacher-call reduction and latency/cost estimates derived from measured counts.
6. Regression detection, rollback and a report of any skill invalidated.
7. OOD and adversarial cases that must still abstain or escalate.

None of these were executed in this pass. The Kit-JEV key was not used as a training set.

## 4. Risks

- A teacher answer is not automatically correct. Promotion must require post-condition checks and
  regression tests; otherwise the runtime learns confident errors.
- Exact-match preset shortcuts can masquerade as learning. They must be instrumented and reported
  separately from retrieved or induced knowledge.
- Without a holdout, improvements can be pure memorization. The next semantic/learning work must
  freeze the holdout before tuning.

## 5. Next measurable experiment

Create a domain dataset with train/validation/test/holdout partitions, run the agent with the teacher
disabled on the baseline, enable teacher escalation only below a confidence threshold, then report:

| Metric | Required |
| :--- | :--- |
| Accuracy before/after | on test and holdout |
| Coverage before/after | decided / total |
| Teacher calls | count and percentage |
| Cost | from measured token usage, not a fixed multiplier |
| Latency | p50/p95 for local, teacher and end-to-end paths |
| Regressions | skills invalidated/rolled back |
| Generalization gap | test vs holdout |

Status: **not implemented / not measured**.
