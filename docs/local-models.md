# Local Model & Distillation Architecture and Decisions (Phase 5)

## 1. Overview
Phase 5 implements a layer of **deterministic, statistical local intelligence** through the `alr-models` crate. The goal is to let ALR run ultra-fast tensor inference (sub-millisecond), distilled from verified experiences, drastically reducing the dependency on LLM calls or external services.

## 2. Safety and Governance Principles
1. **Rules and Hard Constraints Prevail**: Deterministic policies, security rules (`RiskEngine`) and human approval gates sit above any local model prediction.
2. **Abstention on Out-Of-Distribution (OOD)**: The `DistributionShiftDetector` component detects drift relative to the training data. Out-of-distribution states force explicit abstention instead of hallucinating or taking risky decisions.
3. **Cryptographic Integrity (SHA-256)**: Every serialized artifact (`ModelArtifact`) carries a SHA-256 signature of its weights, validated when the runtime loads it.
4. **Data Leakage Prevention**: `ExperienceDataset` strictly isolates the Train, Validation and Holdout splits. No Holdout data enters training or distillation.
5. **Model Poisoning Prevention**: Only verified and approved experiences (`verified: true`) are admitted into distillation.