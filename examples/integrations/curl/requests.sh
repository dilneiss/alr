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
echo "=== 3) Multi-Question Evidence-Grounded Decisions (/v1/decisions) ==="
curl -sS -X POST "${BASE_URL}/v1/decisions" \
  -H "Content-Type: application/json" \
  -d '{
    "decisionPrompt": "Evaluate vendor onboarding from verified SOC 2 report",
    "subject": {"id": "vendor_acme", "type": "vendor", "name": "Acme Cloud Systems"},
    "compatibility": "exa_decisions",
    "profile": "balanced",
    "evidence": [
      {"id": "ev_soc2", "source_type": "audit_report", "excerpt": "Acme Cloud Systems holds active SOC 2 Type II certification with zero critical findings.", "trust_tier": "trusted_external"}
    ],
    "questions": {
      "route": {"type": "choice", "instructions": "Select vendor action", "criteria": {"approve_vendor": "Verified active SOC 2 attestation", "reject_vendor": "Critical security violation"}},
      "soc2_active": {"type": "noul", "proposition": "Acme Cloud Systems holds active SOC 2 Type II certification"}
    }
  }'

echo ""
echo "=== 4) MCP JSON-RPC Parity Tool (alr.decide & alr.decisions.evaluate) ==="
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

echo ""
echo "=== 5) MCP ALR Decisions Tool (alr.decisions.evaluate) ==="
curl -sS -X POST "${BASE_URL}/mcp" \
  -H "Content-Type: application/json" \
  -d '{
    "jsonrpc": "2.0",
    "id": 2,
    "method": "tools/call",
    "params": {
      "name": "alr.decisions.evaluate",
      "arguments": {
        "evidence": [{"id": "ev_1", "source_type": "audit_report", "excerpt": "SOC 2 Type II active with zero critical issues.", "trust_tier": "verified_internal"}],
        "questions": {
          "soc2_ok": {"type": "noul", "proposition": "SOC 2 Type II is active"}
        }
      }
    }
  }'
