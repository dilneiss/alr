# Architecture

## Design principle

ALR's decision hierarchy is documented in [AGENTS.md](../../AGENTS.md): validated deterministic policy, active learned skill or rule, memory, local policy, an LLM teacher for cold-start or low-confidence cases, and human escalation. This is a design rule; the exact path used depends on the subsystem and configuration.

Routine actions should not trigger an LLM call on every step. Suggested procedures must be validated before activation, and decision output alone does not grant authority to execute a tool.

## Workspace

The root [Cargo manifest](../../Cargo.toml) currently lists 25 crates. The table below groups them by the roles documented in repository guidance; for exact public types and dependencies, use each crate's own manifest and source.

| Area | Crates | Role in the system |
| --- | --- | --- |
| Domain foundations | `alr-core` | Shared domain types, kept separate from I/O concerns |
| Persistence and learning | `alr-memory`, `alr-learning` | SQLite-backed memory, optional vector retrieval, local learning and evaluation support |
| Agent loop and interaction | `alr-agent`, `alr-llm`, `alr-perception`, `alr-execution`, `alr-snake` | Agent coordination, teacher abstraction, observations, controlled execution, and a game environment |
| External interaction | `alr-browser`, `alr-connectors` | Browser automation and guarded connector behavior |
| Decisions and models | `alr-models` | Typed, evidence-oriented decision logic and model-related artifacts |
| World and specialized environments | `alr-world`, `alr-spatial`, `alr-environment`, `alr-transfer`, `alr-improvement`, `alr-multiagent`, `alr-games` | Environment, world, spatial, transfer, improvement, multi-agent, and game subsystems; inspect crate docs for current boundaries |
| Validation and isolation | `alr-validation`, `alr-sandbox` | Validation and sandbox components |
| Optional semantic backend | `alr-semantic` | Optional CPU ONNX encoder/NLI backend with artifact identity checks |
| Serving and interfaces | `alr-serving`, `alr-serve`, `alr-mcp`, `alr-cli` | Shared serving, headless runtime, MCP interface, and unified command-line entry point |

## Main runtime paths

### Local decision path

An application sends a typed request to a local library, CLI, or service. The runtime returns a structured result. The caller remains responsible for reviewing the result and enforcing business permissions.

### Teacher-assisted learning path

An LLM teacher may provide a proposal for an unfamiliar task. The proposal must pass validation or simulation before it can be considered for reuse. A failed validation should result in rejection or escalation, not silent promotion.

### Retrieval path

The memory subsystem can persist structured records and can optionally use a Qdrant-backed semantic store. Tenant-scoped filtering is a mandatory invariant for Qdrant access. Semantic encoders are optional; the minimal no-default-features profile is intended to run without ONNX.

### Serving path

Repository guidance identifies REST, MCP, and CLI interfaces for decisions. The Playground also has a documented SystemOne compatibility route. These interfaces have different schemas and should not be conflated; see [Decisions and APIs](05-decisions-and-apis.md).

## Build feature profiles

- The root workspace defines shared dependencies and build profiles in `Cargo.toml`.
- `alr-semantic` is an optional feature area; the workspace manifest disables its default features when included as a shared dependency.
- A minimal CLI build is documented with `--no-default-features`.
- Release qualification is separate from a successful compile. See [Evaluation and limits](09-evaluation-and-limits.md).

## Further reading

- [Detailed architecture guide](../architecture.md)
- [Serving runtime](../production-runtime.md)
- [Crate manifests](../../crates/)
- [Development guide](10-operations-and-development.md)
