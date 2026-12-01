# Reliability and Operational Resilience (alr-agent)

## 1. Action Idempotency (`IdempotencyStore`)

To guarantee that automatic network retries do not fire duplicate messages or internal notes, ALR uses an `IdempotencyStore` with a configurable TTL:
* Every write operation receives or generates a unique idempotency key.
* Requests with identical keys inside the validity window are blocked before reaching the business tools.

## 2. Infinite and Cyclic Loop Detector (`LoopDetector`)

To prevent the agent from entering stuck states:
* **Consecutive Repetition**: Detects whether the same action was repeated $N$ consecutive times with no state transition.
* **Cyclic Repetition**: Identifies alternating two-step patterns ($A \to B \to A \to B \to A \to B$), interrupting execution with a structured error.

## 3. LLM Call Budget (`LlmCallBudget`)

Limits the number of oracle queries allowed per ticket:
* Default of 2 calls at most per ticket.
* Prevents runaway token consumption in exception cases or when intent is undefined.

## 4. Timeouts and Retry Policy

* Hard timeout on every HTTP call (Qdrant, LLM, Embeddings).
* Exponential backoff strategy with jitter for transient network errors.
