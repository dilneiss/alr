# Human-in-the-Loop: Approval Gateway (alr-connectors)

## 1. Approval Principle for High-Risk Actions

External operations classified as `High` or `Critical` risk (such as direct refunds to a checking account or resource deletion) do not execute fully autonomously by default:
1. The agent submits an `ApprovalRequest`.
2. The task status moves to `WaitingForApproval`.
3. A human supervisor approves or rejects the request via MCP (`alr.approval.approve`) or CLI (`cargo run -p alr-cli -- approval approve --request-id <ID>`).
4. Execution resumes only after formal authorization is granted.