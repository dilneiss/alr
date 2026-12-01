# Procedural Skills and Procedural Memory (alr-agent)

## 1. From Declarative to Procedural Knowledge

Traditional models memorize only static facts (*"what it is"*). ALR introduces **Procedural Memory**, which stores executable sequences (*"how to solve it"*):

```json
{
  "name": "handle_refund_pending",
  "version": 1,
  "description": "Resolves tickets about refunds in processing",
  "target_intent": "refund_pending",
  "steps": [
    {
      "tool_name": "get_order",
      "input_template": { "customer_id": "cust_01" }
    },
    {
      "tool_name": "get_payment",
      "input_template": { "customer_id": "cust_01" }
    },
    {
      "tool_name": "get_refund_policy",
      "input_template": {}
    },
    {
      "tool_name": "send_ticket_reply",
      "input_template": {
        "message": "Estorno em processamento no gateway; prazo de 5 a 10 dias úteis."
      }
    }
  ],
  "confidence": 0.95,
  "status": "Active"
}
```

## 2. Skill Lifecycle and Versioning

Every procedural skill goes through a strict validation cycle:

```text
PROPOSED ──► VALIDATION ──► SIMULATION ──► ACTIVE
                                              │
                                              ▼ (successive failures)
                                         DEPRECATED
```

1. **Proposed**: Proposal received from the LLM Teacher in response to an unseen ticket.
2. **Validation**: Validation of parameters, types and registered tools.
3. **Simulation**: Dry run in the simulation sandbox (`is_simulation = true`).
4. **Active**: Enabled for immediate local execution with 0 LLM calls.
5. **Deprecated**: If the success rate drops below 50% after 3 real executions, the skill is revoked for re-evaluation.

## 3. Rollback and Skill Drift Mitigation

When company policies are updated in Qdrant with a new document version, old skills bound to the superseded version may be demoted to `Deprecated`, forcing the agent to request updated guidance from the Oracle.