# ALR Test Suite and Validation

## 1. Overview

The ALR test suite is organized into per-crate unit tests and fundamental integration tests in the root `tests/` directory.

Command to run it:
```bash
cargo test --workspace
```

---

## 2. Fundamental Integration Tests (`tests/fundamental_tests.rs`)

### 1. `test_llm_teaches_once_then_local_execution`
* **Goal**: Experimentally prove the transition from LLM dependency to local autonomy.
* **Scenario**: The agent encounters an unseen situation (high novelty), calls the Oracle exactly once (`calls = 1`), validates and stores the skill. When the same situation repeats, the runtime decides via `LearnedSkill` with **0 new calls** (`calls = 1`).

### 2. `test_knowledge_must_be_verified_before_activation`
* **Goal**: Ensure that defective LLM proposals are never activated.
* **Scenario**: Submits to `ProposalValidator` proposals whose confidence falls outside the $[0.0, 1.0]$ range, forbidden actions and commands that steer the agent straight into a frontal collision. All of them are rejected with a semantic error.

### 3. `test_confidence_triggers_llm_fallback`
* **Goal**: Validate that low composite confidence triggers the fallback to the oracle when allowed.
* **Scenario**: Builds a state with ambiguous values in the policy and checks whether the decision source is `DecisionSource::Llm`.

### 4. `test_known_state_does_not_call_llm`
* **Goal**: Prove that familiar states with a consolidated policy operate with 0 LLM calls.
* **Scenario**: Populates the novelty history and the $Q$ table, firing an autonomous decision with `DecisionSource::NeuralPolicy`.

### 5. `test_q_learning_improves_policy`
* **Goal**: Demonstrate mathematically that Q-Learning training beats the untrained baseline.
* **Scenario**: Runs a battery of episodes before and after learning under the same deterministic seed, proving an increase in score and in average survival steps.

---

## 3. Crate Unit Tests

* `alr-core`: Tests for action conversion, direction symmetry, $L_2$ distance between states, novelty computation and confidence evaluation.
* `alr-snake`: Tests for grid movement, wall collision, self collision, food scoring and the ban on immediate direction reversal.
* `alr-memory`: Tests for in-memory SQLite persistence with table creation, insertion and querying of procedural memories.
* `alr-execution`: Test of the asynchronous keyboard controller through MPSC channels and of the emergency button firing.
