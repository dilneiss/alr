# ALR Decisions API Reference

## Surfaces

| Surface | Invocation | Execution Engine |
|---|---|---|
| **REST** | `POST /v1/decisions` | `alr_serving::decisions::evaluate_decisions_scoped` -> `alr_models::decisions::evaluate_decisions` |
| **MCP (`alr-serve` & `alr mcp`)** | `tools/call` -> `alr.decisions.evaluate` | Identical canonical `evaluate_decisions` service |
| **CLI (offline CPU)** | `alr decisions --input <path-or-json> [--profile balanced] [--risk informational] [--compatibility alr]` | `alr_models::decisions::evaluate_decisions` |

Existing compatibility routes (`/v1/systemone`, `/api/v1/decisions`, `alr.decide`, `alr decide`) remain preserved without breaking changes.

---

## Request Shape (`DecisionsRequest`)

```json
{
  "decisionPrompt": "Evaluate customer dispute evidence for chargeback triage.",
  "subject": {
    "id": "dispute_8841",
    "type": "dispute",
    "name": "Acme Card Dispute"
  },
  "evidence": [
    {
      "id": "ev_ledger_1",
      "source_type": "database",
      "uri": "db://payments/txn_901",
      "excerpt": "Cardholder was billed twice for invoice #901 within 3 seconds.",
      "subject_id": "dispute_8841",
      "trust_tier": "verified_internal",
      "valid_until": "2027-01-01T00:00:00Z"
    }
  ],
  "questions": {
    "action": {
      "type": "choice",
      "instructions": "Select dispute resolution",
      "criteria": {
        "refund_duplicate": "Duplicate billing detected within seconds",
        "deny_dispute": "Valid single charge with signed delivery"
      }
    },
    "is_duplicate_charge": {
      "type": "noul",
      "proposition": "Cardholder was billed twice for invoice #901"
    },
    "severity": {
      "type": "score",
      "criteria": {
        "levels": ["Low routine inquiry", "Moderate fee delay", "High duplicate billing error"],
        "min": 1,
        "max": 3
      }
    }
  },
  "profile": "balanced",
  "risk_class": "financial",
  "consistency": "strong",
  "compatibility": "alr"
}
```

### Question IDs & Structural Limits

- **`questions`**: `1..=100` items (accepts a JSON map `{ "<id>": { ... } }` or array `[ { "id": "<id>", ... } ]`).
- **`question_id`**: Must match `^[A-Za-z0-9_-]{1,64}$`.
- **`Choice` options**: `2..=255` candidate entries (map or array of strings/objects). Evaluated canonically independent of candidate ordering or opaque label identifiers.
- **`Score` levels**: `2..=10` ordinal levels (single rubric or multi-criteria rubric).
- **`evidence`**: Up to `256` items, max `16 KiB` per excerpt, max `256 KiB` total evidence bytes.
- **`decisionPrompt`**: Max `16 KiB`.
- **JSON depth**: Bounded at `16`.

### Profiles (`profile`)

| Profile | Local CPU Behavior |
|---|---|
| `fast` | Strictly lexical + quantitative + rule guards; disables heavy semantic escalation for sub-millisecond triage. |
| `balanced` | Uses cached V9.5+/V9.7+ sequence encoder + governed continual adapter when an approved artifact is loaded; deterministic fallback otherwise. |
| `deep_local` | Enables full local CPU semantic scoring across active evidence + rubric levels under strict CPU budget limits. |

---

## Response Shape & Error Semantics

| Status Code | Meaning |
|---|---|
| `200 OK` | Batch evaluated cleanly. Check per-question `status` (`resolved`, `uncertain`, `abstained`, `conflicting_evidence`, `stale_evidence`, `out_of_scope`, `refused`). |
| `400 Bad Request` | Invalid question count (`0` / `101`), invalid `question_id`, unsafe URI scheme (`javascript:`, `data:`), Choice `<2`/`>255`, Score `<2`/`>10`, JSON depth `>16`, or unknown `risk_class`. |
| `401 Unauthorized` | Missing or invalid Bearer API key when authentication is enabled. |
| `403 Forbidden` | Tenant isolation violation (`x-alr-tenant` mismatch) or governance restriction. |
| `409 Conflict` | `consistency: "strong"` detected an active artifact generation, commit epoch, continual adapter generation, or revocation transition during batch execution. |
| `413 Payload Too Large` | Evidence count, excerpt size, or total evidence byte cap exceeded. |
| `423 Locked` | Serving runtime is quarantined pending restore reconciliation. |
