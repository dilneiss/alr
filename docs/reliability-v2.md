# Reliability V2: Circuit Breaker and Post-Condition Verification

## 1. Circuit Breaker for External Connectors

To prevent prolonged external provider failures from saturating the agent:
* **Closed**: Normal operation.
* **Open**: Tripped after $N$ consecutive failures (default 3 or 5). New calls are blocked immediately with `Circuit Breaker Active`.
* **Half-Open**: After the cooldown window, it authorizes a single probe call to check whether the provider has recovered.

## 2. Idempotency in Write Connectors

REST connectors inject the `Idempotency-Key` header on mutation operations, guaranteeing that retries caused by a temporary network failure do not create duplicate transactions on the external provider.