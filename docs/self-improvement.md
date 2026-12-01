# Autonomous Self-Improvement & Self-Healing (Phase 8)

## 1. Overview
Phase 8 implements the **Self-Improvement Engine** (`alr-improvement`), allowing ALR to automatically detect runtime failures, formulate hypotheses, run controlled experiments in a sandbox, evaluate regressions and promote or revert improvements on governed artifacts (Skills, Policies, Parameters and Models).

## 2. Code Immutability vs Knowledge Self-Improvement
ALR follows a strict rule: **the application source code stays immutable at runtime**. Evolution happens exclusively on versioned, auditable artifacts, guaranteeing reproducibility and prevention against arbitrary execution.

## 3. Self-Healing Cycle Flow
```text
OPERATIONAL FAILURE (Browser, Support, 3D or Model)
       │
       ▼
ROOT CAUSE ANALYSIS (RootCauseAnalyzer)
       │
       ▼
HYPOTHESIS GENERATION (HypothesisEngine - local heuristic or LLM)
       │
       ▼
CONTROLLED EXPERIMENT (Controlled A/B Sandbox)
       │
       ▼
REGRESSION SUITE & SAFETY INVARIANTS
       │
   ┌───┴───┐
   ▼       ▼
REJECTION CANARY PROMOTION (v1 -> v2)
```