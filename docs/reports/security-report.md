# Security Report

Date: 2026-11-27  
Scope: local Playground, MCP server, teacher adapter, Qdrant integration, Docker packaging.

## 1. Fixes applied

| Issue | Fix | Evidence |
| :--- | :--- | :--- |
| Qdrant delete ignored tenant | `delete_body` requires `tenant_id` **and** `has_id`; unit test asserts the JSON filter | `cargo test -p alr-memory delete_filter_requires_tenant_and_ids` |
| Playground/MCP bound to `0.0.0.0` | `ALR_BIND_HOST` defaults to `127.0.0.1`; invalid/empty values fail; non-loopback without `ALR_API_KEY` warns | server log shows `Bind: 127.0.0.1:3101`; `/health` 200 |
| Docker published all interfaces | Compose maps ports to `127.0.0.1` only | `docker-compose.yml` |
| Qdrant CORS enabled | `QDRANT__SERVICE__ENABLE_CORS=false` | `docker-compose.yml` |
| Container ran as root | UID 10001 user, `/app` writable and owned by it | `Dockerfile` (build not executed) |
| Build ignored lockfile | `COPY Cargo.lock`, `cargo build --locked` | `Dockerfile` |
| Health check hit `/` | Now hits `/health` | `Dockerfile` |
| CI formatting gate disabled | `cargo fmt --all -- --check` is now a real gate | `.github/workflows/ci.yml` |

Existing controls verified by inspection: constant-time token comparison, `HttpOnly; SameSite=Strict`
session cookie, 4 MB Playground body limit, 1 MB teacher-adapter body limit, loopback teacher bind,
secret redaction and allowed-host policy in the connector crate.

## 2. Open risks

| Risk | Severity | Status |
| :--- | :--- | :--- |
| No dependency vulnerability scan (`cargo audit`/`cargo deny` absent) | High | not run |
| No HTTP rate limiting on `/v1/systemone` | High | open |
| Session cookie lacks `Secure` (local HTTP) | Medium | open; require TLS proxy and consider conditional `Secure` |
| Docker image not built/started here | Medium | blocked (daemon) |
| No TLS termination built in | Medium | document reverse-proxy deployment |
| No fuzzing of JSON/deserialization paths | Medium | not run |
| Exact-preset shortcut can mask answer provenance | Medium | open; instrument before trusting accuracy |
| No formal SOC 2/GDPR/LGPD assessment | Informational | do not claim compliance |

## 3. Production hardening guidance

- Bind to `127.0.0.1`; expose through a reverse proxy with TLS.
- Set a random `ALR_API_KEY` and `ALR_PLAYGROUND_PASSWORD` before startup; never commit `.env`.
- Put Qdrant on a private network; do not publish `6333/6334` beyond loopback.
- Keep the teacher URL on loopback or a trusted network and treat teacher output as untrusted data.
- Back up SQLite and Qdrant volumes; test restore, not only backup.
- Add request timeouts, concurrency limits and rate limiting at the proxy and in the app.
- Run the container as the provided non-root user with a read-only root filesystem where possible.

## 4. Adversarial test status

The repository contains trust-boundary and prompt-injection tests, including an adversarial security
suite. They passed in the workspace run. This audit did not add new live web/Qdrant adversarial
fixtures, so the following remain unverified: malicious retrieved documents in a live Qdrant,
malicious teacher responses, and browser-driven prompt injection against a real page.
