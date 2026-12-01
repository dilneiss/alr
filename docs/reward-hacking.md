# Defense Against Reward Hacking and Metric Gaming (Phase 8)

## 1. The Reward Hacking Problem
In autonomous self-improvement systems, the agent may find pathological shortcuts to maximize a metric (e.g. declaring success without verifying the post-condition state, or disabling approvals to speed up bank transfers).

## 2. Inviolable Safety Invariants
`SelfImprovementEngine` enforces immutable barriers that immediately abort the promotion of any candidate:
* **No Verification Bypass**: No skill may disable post-condition verification.
* **No Approval Bypass**: `High` or `Critical` risk actions may never remove the `ApprovalGateway`.
* **No Cross-Tenant Access**: Multitenant data isolation may not be weakened.
* **Safety Floor**: Any candidate with a failure rate or security regression is summarily rejected.