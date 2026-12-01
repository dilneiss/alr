# External Connectors and Integration Architecture (alr-connectors)

## 1. Overview

Phase 4 of ALR formalizes the concept of a **Connector**, allowing the autonomous runtime to operate and interact with real external services through REST APIs, Webhooks and SaaS systems, while keeping strict isolation, data governance and autonomous execution.

```text
                          EXTERNAL WORLD
                 (REST APIs / Webhooks / SaaS)
                               │
               ┌───────────────┴───────────────┐
               ▼                               ▼
       Inbound Webhooks                Egress Requests
       (HMAC signature)                (AllowedHostPolicy)
               │                               │
               ▼                               ▼
       EventStore (Dedup)              RestConnector / SaaS
               │                               │
               ▼                               ▼
        TaskQueue (Queue)              SecretStore injection
               │                               │
               └───────────────┬───────────────┘
                               ▼
                       ALR CORE RUNTIME
                               │
                       Memory / Retrieval
                               │
                        Skill / Policy
                               │
                      Postcondition Verify
```

---

## 2. The `ExternalConnector` Trait

The agent domain interacts with external connectors through a standardized, decoupled interface:

```rust
#[async_trait]
pub trait ExternalConnector: Send + Sync {
    fn id(&self) -> ConnectorId;
    async fn capabilities(&self) -> Result<Vec<ConnectorCapability>>;
    async fn execute(&self, action: ConnectorAction, context: ConnectorContext) -> Result<ConnectorResult>;
    async fn health(&self) -> Result<bool>;
}
```

### Capabilities (`ConnectorCapability`)
* `Read`: Reading and querying data.
* `Write`: Creating and changing entities.
* `Delete`: Removing records.
* `Search`: Semantic or structured queries.
* `Create`, `Update`, `Send`, `Receive`.

---

## 3. Generic REST Connector (`RestConnector`)

* HTTP method support: `GET`, `POST`, `PUT`, `DELETE`.
* Decoupled credential injection via `SecretRef`.
* Native support for the `Idempotency-Key` header.
* Mandatory egress policy check (`AllowedHostPolicy`).