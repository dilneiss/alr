# Integration Contract with External Providers

## 1. Standardized Contract (`ProviderContractTests`)

Every external connector integrated into ALR must satisfy the following functional guarantees:
* **Secure Authentication**: Mandatory injection through `SecretStore` (no keys in code).
* **Egress Restriction**: URL validation against `AllowedHostPolicy`.
* **Post-Condition Verification**: Proof that mutations actually changed the external system state.
* **Failure Resilience**: Protection against cascading failures via `CircuitBreaker`.
* **Idempotency**: Duplication prevention on write operations.