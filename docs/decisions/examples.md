# ALR Decisions Usage Examples

Every example below runs **100% locally on CPU** via `POST /v1/decisions`, MCP `alr.decisions.evaluate`, or `alr decisions --input <file>`.

## 1. CLI (Offline Single-Shot CPU Evaluation)

Save any valid `DecisionsRequest` JSON payload (see [decisions-request.schema.json](decisions-request.schema.json)) and evaluate via the standalone CLI:

```bash
cargo run -p alr-cli -- decisions --input examples/decisions/support_refund_escalation.json
```

Profiles and risk classes can also be passed as flags:

```bash
cargo run -p alr-cli -- decisions \
  --input examples/decisions/vendor_onboarding_compliance.json \
  --profile balanced \
  --risk sensitive \
  --compatibility exa_decisions
```

## 2. REST API (`POST /v1/decisions`)

```bash
curl -sS -X POST "http://127.0.0.1:8080/v1/decisions" \
  -H "Authorization: Bearer $ALR_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "decisionPrompt": "Decide refund handling without fabricating missing KYC proof.",
    "subject": { "id": "cust_404", "type": "customer" },
    "compatibility": "exa_decisions",
    "consistency": "strong",
    "evidence": [
      {
        "id": "ledger_1",
        "source_type": "database",
        "excerpt": "Customer was billed twice within 4 seconds for order ORD-88.",
        "subject_id": "cust_404",
        "trust_tier": "verified_internal"
      }
    ],
    "questions": {
      "route": {
        "type": "choice",
        "criteria": {
          "refund_duplicate": "Refund immediate duplicate billing charge",
          "escalate_fraud": "Investigate stolen plastic debit card"
        }
      },
      "is_duplicate": {
        "type": "noul",
        "proposition": "Customer was billed twice for order ORD-88"
      },
      "kyc_verified": {
        "type": "noul",
        "proposition": "Customer passed video KYC re-verification"
      }
    }
  }'
```

Notice how `is_duplicate` resolves to `true` (`TRUE`) with `ledger_1` citations while `kyc_verified` returns `answer: null` (`UNKNOWN`) — never coerced to `false`.

## 3. MCP (`alr.decisions.evaluate`)

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "tools/call",
  "params": {
    "name": "alr.decisions.evaluate",
    "arguments": {
      "decisionPrompt": "Screen release compliance evidence",
      "evidence": [
        {
          "id": "sec_scan",
          "source_type": "log",
          "excerpt": "SBOM generated cleanly and zero critical vulnerabilities detected.",
          "trust_tier": "verified_internal"
        }
      ],
      "questions": {
        "release_ready": {
          "type": "noul",
          "proposition": "SBOM is generated with zero critical vulnerabilities"
        }
      }
    }
  }
}
```
