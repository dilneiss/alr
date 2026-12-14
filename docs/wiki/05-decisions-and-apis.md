# Decisions and APIs

ALR has multiple public interfaces. Pick one deliberately and use that interface's own schema.

## Recommended evidence-oriented decisions API

The current repository README points application integrations to `POST /v1/decisions` and its OpenAPI description at [docs/decisions/openapi.yaml](../decisions/openapi.yaml). The decisions guide and examples document the structured request and response model. Start with:

- [Decision API reference](../decisions/api-reference.md)
- [Decision schema and examples](../decisions/README.md)
- [OpenAPI file](../decisions/openapi.yaml)
- [Python, TypeScript, PHP, Rust, and curl examples](../../examples/integrations/)

The evidence-oriented interface is designed around explicit subjects, evidence records, typed questions, citations, status, and safe handling of uncertainty. Do not infer action authorization from a positive prediction.

## SystemOne compatibility route

The repository also documents `POST /v1/systemone` in the Playground/API documentation. It accepts the SystemOne-style request shape and typed primitives. Installation guidance explicitly distinguishes wire compatibility from semantic parity with JEV Cloud.

Use this endpoint when you need the documented compatible request format. Do not claim that matching JSON shapes means equal accuracy, identical model behavior, or production qualification.

## Typed question types

| Type | Use | Important reading |
| --- | --- | --- |
| `choice` | Choose a named candidate | Compare the returned candidate and distribution with gold labels |
| `noul` | Evaluate a binary proposition | Preserve UNKNOWN and conflicting evidence where applicable |
| `score` | Evaluate an ordered set of levels | Confirm scale order and label mapping |
| `fan-out` | Repository-specific aggregate of multiple decisions | Check the corresponding API guide before depending on it |

For exact fields, constraints, response variants, and error behavior, use the linked schemas and current API reference rather than copying a partial schema into this overview.

## Basic local request pattern

The API docs show a request with a state and a map of named questions. A typical application flow is:

1. Prepare the case and evidence on the server side.
2. Send the smallest relevant input over an authenticated local or private endpoint.
3. Validate the HTTP status and response schema.
4. Inspect citations, answer status, and confidence.
5. Apply business rules and authorization separately.
6. Log a sanitized request identifier and the decision outcome; avoid storing secrets or unnecessary personal data.

## Authentication and endpoints

The installation guide documents the API key as `ALR_API_KEY` and Bearer authentication when protected mode is configured. It also documents a development/open mode when no key is configured. Never deploy an unprotected endpoint to a public network without an explicit security review.

The ports and CLI commands listed in [API documentation](../api-reference.md) refer to distinct services. Check the current service configuration before exposing a port.

## MCP and CLI

- **CLI:** evaluate a checked-in JSON request with `alr decisions --input <file>`.
- **MCP:** the repository documents `alr.decisions.evaluate` for evidence-grounded decisions. See [decision MCP guide](../decisions/README.md).
- **General MCP:** the broader `alr-mcp` catalog is described in [operations](../operations.md).

## Integration checklist

- Pin a reproducible request schema and runtime version.
- Test on a held-out, representative dataset.
- Decide how UNKNOWN, conflict, low confidence, and missing citations are handled.
- Keep credentials server-side.
- Enforce tenant scoping and downstream permissions.
- Record errors and review disagreement cases.
- Re-run evaluation when source, model, dataset, or decision policy changes.
