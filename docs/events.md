# Webhooks, EventStore and Deduplication (alr-connectors)

## 1. Inbound Event Pipeline

```text
Incoming Webhook (HTTP POST)
             │
             ▼
HMAC-SHA256 Signature Validation (WebhookValidator)
             │
             ▼
Deterministic Payload Hash Computation
             │
             ▼
Deduplication in the EventStore (Exactly-Once)
             │
             ▼
Enqueueing in the TaskQueue (AgentTask)
```

## 2. Cryptographic Signature Validation

Unsigned webhooks are rejected:
```rust
WebhookValidator::verify_signature(secret, &payload_bytes, &hex_signature)?;
```

## 3. Strict Deduplication

If the same event is resent because of network retries from the external provider, the `EventStore` detects the identical hash and discards the duplicate, guaranteeing that **exactly one logical task is created**.