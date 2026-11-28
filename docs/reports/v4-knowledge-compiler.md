# V4 Knowledge Compiler

Revision `5e8dc46f2a2b` · Snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Module `crates/alr-models/src/knowledge.rs`

Status: **implemented** (experimental capability) · **partially validated** (unit tests only;
no end-to-end evaluation on a real corpus).

## 1. Purpose

Compile validated examples into a compact artifact so a repeated problem does not need
another teacher call. The compiler reuses the existing skill lifecycle
(`LearnedSkill`: Proposed → Validated → Active → Monitored → Degraded → Revoked) instead of
creating a second skill system.

## 2. Input

`KnowledgeProposal` — skill id, intent, domain, origin, labelled examples, held-out positive
checks, hard negatives, required capabilities, model dependencies.

Teacher output enters only through `KnowledgeProposal::from_teacher_json`, which treats the
payload as data. Any of `code`, `script`, `shell`, `command`, `exec`, `eval` present and
non-empty makes the proposal an error. The test suite asserts that `"code": "rm -rf /"` is
rejected rather than stripped.

## 3. Artifact

`CompiledSkill` (JSON, schema 1):

| Field | Content |
|---|---|
| `skill_id`, `intent`, `domain`, `version` | identity |
| `positive_prototype` | intent centroid tokens with weights |
| `negative_prototypes` | every other learned centroid (the boundary is explicit) |
| `decision_threshold` | minimum similarity for a decision |
| `lifecycle_state` | `validated` at most — compilation cannot activate |
| `validation` | gate accuracy, positives/negatives passed and seen |
| `provenance` | origin, example count, domain |
| `required_capabilities`, `model_dependencies` | what serving needs |
| `calibration_artifact` | reserved; `null` when none applies |
| `revoked` | revocation flag |

## 4. Gate

`KnowledgeCompiler::compile` fails when the skill does not reach `Validated` or the validation
report is not accepted. It never lowers the threshold to make a candidate pass: the failing
test asserts an error is returned instead.

## 5. Tests (5, all passing)

1. compiles a validated artifact with a visible negative boundary;
2. a failing gate is an error, not a weaker threshold;
3. teacher payload with executable fields is rejected;
4. teacher payload without executables is accepted as data;
5. artifact round-trips through JSON.

## 6. What is not done

* No persistence to the skill registry; the artifact is produced in memory and serialized by
  the caller.
* No measured before/after on the Kit-JEV catalog: compiling the lexical heuristics into
  skills would largely duplicate them, and doing it on the semantic strategies would encode a
  strategy that was rejected on its own merits.
* No revocation test at the artifact level beyond the reused `LearnedSkill` lifecycle (see
  `tests/v4_security_and_semantics.rs::revoked_skill_cannot_decide_even_for_a_perfectly_matching_input`).

## 7. Reproduction

```bash
cargo test -p alr-models --lib knowledge
```

## 8. Honest status

This is an architectural slice with enforced safety properties, not a demonstrated
improvement. Claiming knowledge compilation "works" would require an evaluation showing that
compiled skills match teacher accuracy on unseen examples, which has not been run.
