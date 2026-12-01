# Task Graphs & Inter-Agent Communication (Phase 9)

## 1. TaskGraph and Dependency Resolution
`TaskGraph` models execution steps deterministically:
- Data collection tasks (e.g. `retrieve_customer` and `retrieve_policy`) run in parallel.
- Dependent tasks (e.g. `execute_reply`) wait for the mandatory completion of all predecessor nodes.

## 2. Blackboard and the AgentMessage Protocol
Messages exchanged between agents use the structured `AgentMessage` envelope:
- Formal types: `Task`, `Result`, `Observation`, `Hypothesis`, `Verification`, `CriticReview`, `SafetyStop`.
- Every payload published on the `Blackboard` is cataloged with `sender_id`, `confidence`, `trust_level` and `timestamp` metadata.