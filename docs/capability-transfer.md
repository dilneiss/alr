# Capability Transfer & Generalization (Phase 7)

## 1. Overview
Phase 7 introduces the **Capability Transfer System** (`alr-transfer`), allowing the runtime to reuse skills learned in environment $A$ and transfer them successfully to new environments $B, C, D, E$ (Holdout) and external games, without depending on full retraining or permanent LLM control.

## 2. Knowledge Hierarchy
1. **Instance Knowledge**: Absolute coordinates and selectors specific to a single run.
2. **Environment Knowledge**: Particularities of that simulator's action and observation space.
3. **Skill**: Concrete procedural rule adapted to the environment.
4. **Abstract Skill**: Generalized principle (e.g. *"steer away from the obstacle towards open space"*).
5. **Transferable Capability**: Autonomous capability of invariant domain (`navigate`, `avoid`, `collect`, `inspect`).

## 3. Capability Poisoning Prevention
Unsuccessful adaptations in new or noisy environments are not promoted directly to the global catalog. Every candidate capability goes through a validation sandbox and holdout before updating the active version.
