# Learning and models

## Learning lifecycle

The repository presents learning as a governed lifecycle rather than unrestricted runtime source-code modification:

1. Record task examples or transitions.
2. Train or derive a candidate policy, skill, or model artifact.
3. Validate it in an isolated or held-out setting.
4. Compare it with a baseline and inspect regressions.
5. Promote only when the required evidence and approval gates pass.
6. Keep an audit trail and a path to reject or roll back the candidate.

The exact lifecycle differs across subsystems. Read [Learning](../learning.md), [Model Governance](../model-governance.md), [Capability Transfer](../capability-transfer.md), and the crate-specific documentation before relying on a particular workflow.

## Teacher and local policy

A configured LLM teacher may help with cold-start or unfamiliar inputs. ALR's design guidance says routine action should not call the teacher every time. A proposal is not automatically a trusted rule: validation, safety constraints, and governance determine whether it can be reused.

## Candidate artifacts

The repository documents model and knowledge artifact formats, semantic representations, and governance services. Treat artifacts as versioned inputs. Before promotion, bind evaluation results to:

- Exact source and executable identities.
- Model or candidate artifact digest.
- Dataset and split identity.
- Decision policy and thresholds.
- Evaluation code and run configuration.

If any identity changes, previous measurements do not automatically carry forward.

## Optional semantic backend

The `alr-semantic` crate is an optional CPU ONNX encoder/NLI backend according to repository guidance. The minimal `--no-default-features` profile is intended to work without ONNX. Encoder files and model revisions should be checked against the project's integrity rules; see [Local models](../local-models.md) and [Model Governance](../model-governance.md).

## What a local-learning result means

A successful training command or a low latency measurement does not prove semantic correctness. Use held-out task labels, inspect false positives and false negatives, report coverage and abstention alongside accuracy, and keep the candidate in research state until its required gates pass.

## Further reading

- [Learning guide](../learning.md)
- [Model governance](../model-governance.md)
- [Generalization](../generalization.md)
- [Evaluation and limits](09-evaluation-and-limits.md)
