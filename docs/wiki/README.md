# ALR Project Wiki

**ALR (Autonomous Learning Runtime)** is a Rust workspace for building local-first decision and agent runtimes. Its guiding idea is:

> The LLM can teach an agent, but it does not need to permanently control the agent.

This wiki is a practical map of the repository. It explains the design, setup, interfaces, safety boundaries, evaluation practice, and the current evidence status. It complements the detailed documents under `docs/` rather than replacing them.

![ALR Playground tour](../../static/alr-playground-tour.gif)

*The repository's existing Playground tour. The screenshots and animation are illustrative UI captures; use the local run instructions to interact with the software.*

## Start here

| If you want to… | Read |
| --- | --- |
| Understand the project and its intended use | [Project overview](01-project-overview.md) |
| See how the workspace fits together | [Architecture](02-architecture.md) |
| Install the CLI and run an example | [Getting started](03-getting-started.md) |
| Explore the web interface | [Playground guide](04-playground-guide.md) |
| Integrate a typed decision API | [Decisions and APIs](05-decisions-and-apis.md) |
| Understand learning and model governance | [Learning and models](06-learning-and-models.md) |
| Choose storage and retrieval options | [Memory and data](07-memory-and-data.md) |
| Review trust boundaries and safety | [Security and safety](08-security-and-safety.md) |
| Interpret accuracy and benchmark claims | [Evaluation and limits](09-evaluation-and-limits.md) |
| Operate, troubleshoot, or contribute | [Operations and development](10-operations-and-development.md) |
| Find terms and common answers | [Glossary and FAQ](11-glossary-and-faq.md) |

## Current status: read before relying on a metric

The repository's [agent guidance](../../AGENTS.md) records the V9.9.3 mission as **in progress and not promoted**. Its frozen qualification snapshot (dated December 5, 2026) reported 23 measured gates: 11 passing and 12 failing, with 9 additional gates unmeasured. The same file reports unresolved decision-quality measurements, including 36.3% answer accuracy for ALR Decisions in that snapshot. These are historical, source-bound measurements—not a claim about every current branch or workload.

A later source change requires a fresh evaluation bound to the exact source, executable, policy, and dataset. Do not describe wire compatibility with JEV as accuracy parity. See [Evaluation and limits](09-evaluation-and-limits.md).

## Useful links

- [Repository README](../../README.md) — concise introduction and first CLI example.
- [Documentation directory](../) — detailed API, installation, operations, security, benchmarks, and subsystem guides.
- [Demos catalog](../../README_DEMOS.md) — runnable demonstration inventory.
- [GitHub Actions](https://github.com/dilneiss/alr/actions) — workflow status for published commits.
- [Issue tracker](https://github.com/dilneiss/alr/issues) — report reproducible defects with sanitized examples.

## Repository map

- `crates/` — Rust workspace crates.
- `examples/` — decision payloads, integrations, and runnable demonstrations.
- `docs/` — detailed guides, specifications, audits, and reports.
- `static/` — Playground and documentation imagery/assets.
- `scripts/` — local validation and development utilities.
- `data/` — datasets and research artifacts; check the relevant manifest before reuse.
- `Cargo.toml` — workspace membership, shared dependencies, and build profiles.

## Navigation

A GitHub Wiki-style sidebar is provided in [_Sidebar.md](_Sidebar.md). These pages live in the repository under `docs/wiki/`, so review history and source links remain available alongside the code.
