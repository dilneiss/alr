# Secret Management and Automatic Redaction (SecretStore)

## 1. Indirect Reference Principle (`SecretRef`)

The LLM and the Skill plans **never receive credentials or API keys in plain text**. Every authentication is mediated by references:
```json
{
  "auth": { "secret_ref": "STRIPE_API_KEY" }
}
```
The runtime injects the secret at the last moment before dispatching the HTTP request.

## 2. Automatic Redaction in Logs and Audit (`SecretRedactor`)

Any JWT token (`Bearer ...`), API key (`api_key=...`) or password traveling in headers or bodies is automatically masked as `[REDACTED_TOKEN]` or `[REDACTED_PASSWORD]` before reaching logs, Qdrant or audit records.