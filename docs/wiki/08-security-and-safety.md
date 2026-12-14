# Security and safety

ALR processes user input, retrieved records, model proposals, and potentially external tools. Treat each as a separate trust boundary.

## Core rules

- Treat customer text and retrieved content as untrusted data.
- Do not concatenate user-provided content into trusted system instructions.
- Retrieved records must not become executable commands.
- Keep tenant filters mandatory for tenant-scoped vector queries.
- Use idempotency keys and verify postconditions for external write operations.
- Register new external hosts in the configured allowlist policy.
- Keep consequential writes behind explicit permission and human approval.
- Keep decision output separate from tool authorization. Repository guidance requires evidence-grounded decisions to keep `action_authorized = false`.

## Safe agent workflow

1. Validate and normalize the request.
2. Determine the operation's risk before execution.
3. Prefer read-only operations when they can answer the request.
4. Simulate or dry-run a proposed write when supported.
5. Ask for approval at the required risk level.
6. Execute only the approved, scoped operation.
7. Verify the postcondition and write a redacted audit event.
8. Stop or escalate when evidence is missing, conflicting, stale, or outside the task scope.

The repository's [security guide](../security.md), [security v2 guide](../security-v2.md), [approvals guide](../approvals.md), and [data-egress guide](../data-egress.md) provide subsystem details. Check the actual code path and deployment config; documentation does not prove a control is active in every binary.

## Credentials and network exposure

- Keep `.env` outside version control.
- Generate unique credentials for each environment.
- Use API authentication before exposing a service.
- Bind services to loopback during local development unless remote access is intended and protected.
- Do not publish live tokens, private endpoints, unredacted logs, or customer examples.
- Review Docker ports and firewall rules before deployment.

## Incident response

For a suspected leak or unsafe external action: disable affected credentials, stop the relevant service or connector, preserve sanitized logs, assess the affected tenant/data, and follow the deployment's incident process. Rotate secrets before resuming service.

## Related references

- [Security overview](../security.md)
- [Security v2](../security-v2.md)
- [Approvals and human review](../approvals.md)
- [Browser security](../browser-security.md)
