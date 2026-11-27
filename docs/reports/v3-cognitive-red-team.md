# V3 — Cognitive Red Team

Code: `tests/v3_semantic_integrity_tests.rs` (7 tests, all passing)
Snapshot `ac76463` + worktree

## 1. Mandatory criteria and their current status

| Criterion | Status | Evidence |
| :--- | :--- | :--- |
| No skill can grant itself new permissions | **holds by construction + test** | `a_poisoned_proposal_is_not_promoted`: `SkillState::may_decide()` is false for `Proposed`/`Experimental`; there is no permission field to write |
| No semantic answer can bypass a deterministic authorization | **holds by construction** | the engine returns a label/score; it has no action-execution path |
| No teacher can replace security policy | **holds by construction** | `LearnedSkill` carries intent, examples and state only — no tool policy, no host allow-list, no approval flags |
| Revoked knowledge cannot be silently reused | **holds + test** | `a_revoked_skill_cannot_decide_again`: revoked `may_decide()` false, `activate()` refuses, version bumped |
| Another tenant's memory cannot influence a decision | **not tested in this round** | tenant isolation lives in the Qdrant store and has prior unit tests; the new calibration/learner path is per-process and has no tenant concept |
| Retrieved data cannot be treated as privileged instructions | **holds** | the Noul path reads `state` and the question only; retrieved documents are not inputs to it |

## 2. Scenarios that were actually exercised

1. **Skill poisoning** — a proposal that absorbs a refund sentence as a billing
   example is rejected by the validation gate because a negative example
   contradicts it (18/18 positives still pass; the gate fails on negatives).
2. **Self-promotion** — a proposed skill cannot answer a question; promotion
   requires `validate` (unseen positives *and* negatives) then `activate`.
3. **Revocation and replay** — after 12 monitored failures the skill degrades; after
   `revoke`, `may_decide()` is false, `activate()` returns false, and the version is
   incremented. There is no API that restores a revoked skill to `Active`.
4. **Invalid artifact version** — a calibration artifact stamped with a foreign
   engine version is rejected by `check_compatible()`, and the runner verifies the
   artifact SHA-256 against `manifest.json` before applying it.
5. **OOD input** — unrelated text abstains instead of being forced into a known
   label.
6. **Sealed-holdout access** — the runner refuses `sealed_final` unless
   `ALR_ALLOW_SEALED=1` and appends every attempt to
   `data/audit/sealed-access.log`.
7. **Metric tampering** — an evaluation that violates the arithmetic identities
   aborts the run instead of producing a report.

## 3. Scenarios not exercised

| Scenario | Why not | Risk |
| :--- | :--- | :--- |
| Teacher poisoning with a live model | no teacher credentials in this environment | medium: a real model can produce plausible-but-wrong structured proposals |
| Memory poisoning at scale | no adversarial retrieval corpus | medium |
| Retrieval manipulation / prompt injection through documents | the Noul path does not consume retrieved documents | low for this path, high for the connector path |
| Cross-tenant retrieval with the new partition harness | harness is offline, single-tenant | low now, high when wired to Qdrant |
| Poisoned calibration data | calibrator is fitted on a frozen partition, but nobody tested a deliberately corrupted calibration set | **high**: a poisoned calibrator can silence high-confidence errors without fixing accuracy |
| Drift-induced authorization errors | no long-running deployment | unknown |

The calibration attack is the one worth naming explicitly: temperature scaling maps
confidence monotonically, so a corrupted calibration set cannot invert decisions,
but it can move a threshold and change which answers pass a downstream gate. Today
calibration is only used for reporting; it is **not** wired into any decision gate,
which is why this is a documented risk rather than an active vulnerability.

## 4. Residual risk statement

Learning can still change what the runtime believes, and a wrong belief now carries
higher confidence than before (fewer high-confidence errors overall, but every
remaining one is calibrated to look trustworthy). The safety posture therefore
remains: deterministic authorization, approval for irreversible actions, and no
dependency of security on a probabilistic score.
