# LLM Teacher Oracle (alr-llm)

## 1. The On-Demand Oracle Principle

In ALR, the LLM is never the direct driver of routine actions. It operates as a senior specialist consulted only when the system:
1. Detects a state with a high novelty score ($> 0.60$);
2. Shows insufficient composite confidence ($< 0.85$);
3. Hits repeated failures in a region of the state space.

## 2. Mandatory Structured Output

Free-text answers are summarily forbidden in decision making. Every response from any LLM is typed and structured through a strict JSON Schema:

```json
{
  "knowledge_type": "policy",
  "state_conditions": {
    "danger_front": false,
    "food_right": true
  },
  "action": {
    "type": "RIGHT"
  },
  "reason": "The food is to the right and there is no immediate danger",
  "confidence": 0.95
}
```

## 3. Two-Stage Validation (ProposalValidator)

Before a knowledge proposal becomes an executable rule/skill, it goes through:

1. **Syntactic Validation**:
   * Confidence within the $[0.0, 1.0]$ range.
   * Non-empty action identifier recognized by the environment.
   * Rejection of anomalous tokens or commands.

2. **Semantic Validation (Safety Sandbox)**:
   * Check against the danger sensors of the current state. If the oracle suggests moving straight into a cell already identified as an obstacle or body, the proposal is **rejected immediately**, logging an audit alert and preventing the agent from killing itself.

## 4. Knowledge Lifecycle

Every piece of generated knowledge evolves through a finite state machine:
```text
PROPOSED ──► TESTING ──► VERIFIED ──► ACTIVE
                                          │
                                          ▼
                                     DEPRECATED
```
If an active skill accumulates a success rate below 20% after 5 executions, it is automatically demoted to `Deprecated`.

## 5. Available Implementations

* `MockLlmTeacher`: Deterministic in-memory implementation used in CI, integration tests and benchmarks with no API cost or internet connection.
* `OpenAiCompatibleLlmTeacher`: Asynchronous adapter that consumes any OpenAI-compatible endpoint (`/chat/completions`), configurable via:
  * `LLM_BASE_URL`
  * `LLM_API_KEY`
  * `LLM_MODEL`
