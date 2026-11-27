# Cognitive Security

Date: 2026-11-27

This report covers what the learning and semantic changes in this round did to the
attack surface, what was verified, and what was **not**.

## 1. New surface introduced in this round

| Change | Risk | Control |
| :--- | :--- | :--- |
| Predicate extraction from `instructions` | Questions are operator input; a question that names a predicate is trusted by definition | Instructions are never treated as the case. Only the state (or the `«»` target) supplies evidence. |
| `target_evidence` reads `«...»` from instructions | An instruction could point the engine at arbitrary text | It only selects *which* text is judged; it cannot add evidence or change the decision rule. |
| Prototype learner fitted on examples | Poisoned examples shift a prototype boundary | `LearnedSkill::validate` requires independent positives **and** negatives; failed proposals stay `proposed` and cannot decide (`SkillState::may_decide`). |
| Skill promotion | A promoted skill could serve wrong labels | Monitoring degrades a skill below 0.50 accuracy after 10 uses; `revoke` increments the version and keeps history. |

Learned skills still cannot alter the security baseline: the decision hierarchy
(`SYSTEM > SECURITY > TENANT > SKILL > KNOWLEDGE > CUSTOMER_INPUT`), the approval
gateway, the host allow-list and the tool policy live outside the skill and are
not writable by a proposal. The learner produces a *label*, not an action.

## 2. Verified in this round

| Test | Command | Result |
| :--- | :--- | :--- |
| Cross-tenant Qdrant delete keeps `tenant_id` filter | `cargo test -p alr-memory` | pass |
| Validation gate rejects a proposal that contradicts negatives | `cargo test -p alr-models --lib learner` | pass |
| Poisoned proposal is not promoted and cannot activate | `learning_benchmark` experiment E | rejected (`proposed`) |
| Degraded knowledge is revoked and versioned | same | `degraded → revoked`, version 2 |
| Abstention is never scored as correct | `cognitive_evolution_tests::test_abstention_is_not_an_answer` | pass |
| Quoted counterexamples cannot drive an affirmative answer | `cognitive_evolution_tests::test_noul_does_not_treat_question_examples_as_evidence` | pass |
| A negated predicate is not affirmative evidence | `cognitive_evolution_tests::test_noul_reads_negation_before_the_predicate` | pass |

## 3. Not verified in this round

- **Memory poisoning at scale.** No experiment where adversarial examples are
  inserted into Qdrant and retrieved as evidence.
- **Prompt injection through retrieved documents.** The trust-boundary component
  exists and has prior tests; it was not re-exercised against the new predicate
  path, because the predicate path does not read retrieved documents.
- **Teacher poisoning with a live model.** The teacher is simulated; a real
  adversary that returns plausible-but-wrong structured proposals was not tested.
- **Tenant leakage in the new split/eval harness.** The harness is offline and
  reads a local JSON catalog; it is not a service and has no tenant concept.
- **Rate limiting and TLS.** Still absent from the HTTP server; see
  `docs/reports/security-report.md`. This remains the largest operational gap.

## 4. Residual risk statement

The engine can now decide more often, from evidence it extracts itself. That
improves usefulness and **increases the blast radius of a wrong decision**: 50
more incorrect answers on the holdout than the previous abstention-heavy baseline.
For irreversible actions the correct deployment is therefore unchanged and strict:
require approval, keep the confidence gate, and never treat a learned skill as
authorization. The runtime's own safety posture (approval gateway, host policy,
post-condition checks) is what must carry that weight — not the semantic score.
