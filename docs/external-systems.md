# External Systems and the Real Phase 4 Provider

## 1. Chosen Provider: SaaS Helpdesk & CRM Provider

To demonstrate the real integration, ALR implements `HelpdeskSaaSConnector`:
* Real read operations: `read_ticket`, `read_customer`.
* Real write operations: `reply_ticket`.
* **Post-Condition Verification**:
  Sending a reply to the ticket is not considered successful merely because of the HTTP 200 response. The connector re-reads the ticket state and validates that `status == "Resolved"`.

## 2. Real E2E Configuration (`ALR_REAL_E2E`)

The system runs in two modes:
1. **Offline Mode (Default / CI)**: Uses in-memory providers and mocks, running all 50 tests with no network cost or external dependencies.
2. **Real E2E Mode (`ALR_REAL_E2E=true`)**: Connects to real external providers configured in `.env`.