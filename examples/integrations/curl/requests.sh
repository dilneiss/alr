#!/usr/bin/env bash
# ALR V5 cURL integration examples for REST (/v1/systemone), Learning Lab, and MCP (/mcp).
set -euo pipefail

BASE_URL="${ALR_BASE_URL:-http://127.0.0.1:3000}"

echo "=== 1) Health Check ==="
curl -sS "${BASE_URL}/health"

echo ""
echo "=== 2) Canonical Typed Decision (/v1/systemone) ==="
curl -sS -X POST "${BASE_URL}/v1/systemone" \
  -H "Content-Type: application/json" \
  -d '{
    "state": "I was charged twice for the same transaction yesterday.",
    "questions": {
      "intent": {
        "type": "choice",
        "instructions": "Classify support intent",
        "criteria": {
          "transaction_charged_twice": "duplicate transaction charge",
          "cancel_transfer": "cancel bank transfer",
          "card_arrival": "card delivery delay"
        }
      }
    }
  }'

echo ""
echo "=== 3) MCP JSON-RPC Parity Tool (alr.decide) ==="
curl -sS -X POST "${BASE_URL}/mcp" \
  -H "Content-Type: application/json" \
  -d '{
    "jsonrpc": "2.0",
    "id": 1,
    "method": "tools/call",
    "params": {
      "name": "alr.decide",
      "arguments": {
        "risk_class": "financial",
        "request": {
          "state": "Please cancel my pending transfer immediately.",
          "questions": {
            "intent": {
              "type": "choice",
              "instructions": "Classify support intent",
              "criteria": {
                "cancel_transfer": "cancel pending bank transfer",
                "Refund_not_showing_up": "missing refund"
              }
            }
          }
        }
      }
    }
  }'
