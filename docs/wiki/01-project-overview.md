# Project overview

## What ALR is

ALR is an open-source Rust project that combines typed decision interfaces with agent, learning, memory, and serving components. It is intended to help applications make structured decisions locally, inspect the evidence behind them, and keep execution authority in the application or an explicitly governed tool layer.

The core design principle is that an LLM may help teach or handle unfamiliar cases, while routine behavior should be served by a validated local policy, skill, or deterministic rule where the task supports it.

## What ALR is not

- It is not a guarantee of 100% correctness or universal reasoning.
- It is not automatically equivalent in answer quality to a hosted JEV service. The compatible request format is an integration feature, not an accuracy result.
- It is not a substitute for domain validation, human review, or application-level authorization.
- It is not a promise that every Playground panel controls a real external system. Some examples use simulated data or dry-run behavior.
- It is not a general-purpose autonomous system that should be given unrestricted access.

## The typed decision primitives

| Primitive | Question shape | Typical output |
| --- | --- | --- |
| **Choice** | Select a candidate from named alternatives | Candidate key and a probability distribution |
| **Noul** | Estimate a binary proposition | TRUE, FALSE, UNKNOWN, or a conflicting state, depending on the API and evidence |
| **Score** | Rate an item against an ordered scale | A score, distribution, and scale labels |

The primitives make output schemas easier to consume than free-form text. They do not make an answer correct by themselves: quality depends on the evidence, task definition, model or policy, and evaluation set.

## Typical request lifecycle

1. An application submits a subject, evidence, and typed questions.
2. ALR validates the request shape and applies its configured decision path.
3. The response contains typed answers and, where supported, citations, confidence, status, and abstention information.
4. The application decides whether to accept the result, ask for review, or take a separate action.
5. Evaluation compares the output with task-specific gold labels.

## Who may find it useful

- Rust teams that want a local decision runtime or an embeddable component.
- Backend teams that need a REST or MCP interface for structured decisions.
- Researchers evaluating local policies, learning, retrieval, or agent behavior.
- Developers exploring the included Playground and demonstrations.

## Start with a bounded use case

Choose one narrow task (for example, routing a support request), define the candidate labels and edge cases, and assemble a representative held-out set. Keep financial, legal, account, safety, and other consequential actions behind application-level checks and human review.

## Explore the repository

- [Getting started](03-getting-started.md)
- [Architecture](02-architecture.md)
- [Decision API](05-decisions-and-apis.md)
- [Evaluation guidance](09-evaluation-and-limits.md)
- [Project README](../../README.md)
