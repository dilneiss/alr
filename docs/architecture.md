# ALR Architecture (Autonomous Learning Runtime)

## 1. Overview

ALR was designed around the principle of **independence from external oracles for continuous action**. Its central goal is to ensure that high-level intelligence (the LLM) acts as a sporadic teacher, while day-to-day execution happens at native machine level in Rust.

## 2. Module and Responsibility Diagram

```text
┌───────────────────────────────────────────────────────────┐
│                          alr-cli                          │
└─────────┬───────────────────┬───────────────────┬─────────┘
          │                   │                   │
          ▼                   ▼                   ▼
     alr-agent ────────► alr-learning        alr-mcp
     (Loop, Skills)       (Q-Table, Buffer)   (OpenCode Server)
          │                   │
          ├───────────────────┼───────────────────┐
          ▼                   ▼                   ▼
      alr-core            alr-memory           alr-llm
    (State, Action,      (SQLite Store,      (Mock / OpenAI)
    Novelty, Conf)        WAL Persistence)
          │                   │
          ├───────────────────┘
          ▼
   alr-perception ◄────── alr-snake ◄────── alr-execution
  (Visual Detector)      (Game Engine)     (Safe Keyboard)
```

## 3. Hierarchical Decision Flow

On every frame or perception cycle:
1. **Perception**: the environment emits a raw image (`RawImage`) or a grid observation.
2. **State Construction**: the feature vector $S = [d_{front}, d_{left}, d_{right}, f_{up}, f_{down}, f_{left}, f_{right}, dir]$ is assembled.
3. **Novelty Computation**: `DensityNoveltyDetector` evaluates the Euclidean $L_2$ distance against the $K$ nearest neighbors in the already observed state space.
4. **Skill Retrieval**: `SkillManager` checks whether an active memorized rule covers the state hash.
5. **Policy Prediction**: the local $Q$-Table computes $Q(s, a)$ for every valid action and derives a Softmax distribution.
6. **Confidence Assessment**: `ConfidenceEngine` weighs history, density, policy margin and novelty.
7. **Decision Fork**:
   * If $C \ge \text{threshold}$ and the state is familiar $\to$ **Autonomous Local Decision**.
   * If $C < \text{threshold}$ or novelty is extreme $\to$ **LLM Teacher Consultation**.
8. **Rigorous Validation**: if the LLM returns a proposal, it goes through syntactic and semantic verification before being promoted to `Active`.
9. **Safe Execution**: the action passes through `SafeInputController` with rate limiting and an emergency lock.
10. **Learning**: the transition $(s, a, r, s')$ is persisted in SQLite and updates $Q(s, a)$.

## 4. Core Isolation

The `alr-core` crate has no dependency on GUI libraries, HTTP LLM providers or specific databases. All persistence is mediated by the `MemoryStore` trait, making it possible to add vector backends (e.g. Qdrant) later without touching the domain.
