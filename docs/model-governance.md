# Local Model Governance & Lifecycle (Phase 5)

## 1. Registry & Versioning
`ModelRegistry` tracks versions of models trained for each task (`snake_move_policy`, `support_intent_classifier`, etc.):
- **States**: `InTraining`, `Validation`, `Active`, `Deprecated`.
- **Activation**: Only models with accuracy validated on a Holdout and an intact SHA-256 signature are promoted to `Active`.
- **Instant Rollback**: Support for rolling back to previous stable versions via CLI (`cargo run -p alr-cli -- model rollback --name <NAME> --version <VER>`) or MCP (`alr.model.rollback`).

## 2. Model Cards
Every registered model has a `ModelCard` declaring:
- Purpose and scope of operation.
- Hash of the training data.
- Known limitations and documented failure modes.
- Risk class and accuracy metrics.

## 3. Evaluation and Metrics
`ModelEvaluator` computes:
- Accuracy on Train, Validation and Holdout.
- Average latency per inference (in nanoseconds).
- Abstention rate due to distributional drift.
