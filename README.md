<div align="center">
  <img src="static/alr-logo.webp" alt="Autonomous Learning Runtime (ALR) Logo" width="180" />
  <h1>Autonomous Learning Runtime (ALR)</h1>
  <h3>Local-first typed AI decision engine</h3>
  <p><strong>Open-source alternative to JEV / TypeSafe AI.</strong> Give agents programmable decisions (<code>Choice</code>, <code>Noul</code>, <code>Score</code>) that run on local CPU in microseconds — and let validated experience replace repeated inference.</p>
</div>

[![CI](https://github.com/dilneiss/alr/actions/workflows/ci.yml/badge.svg)](https://github.com/dilneiss/alr/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/License-MIT%2FApache--2.0-green.svg)](LICENSE-MIT)
[![Rust](https://img.shields.io/badge/Rust-1.80%2B-blue.svg)](https://www.rust-lang.org)
[![Local decisions](https://img.shields.io/badge/Local%20decisions-%240.00%20marginal-success.svg)](#reproducible-benchmarks)
[![Internal decision](https://img.shields.io/badge/Internal%20decision-2.5%20%C2%B5s%20measured-blueviolet.svg)](#reproducible-benchmarks)
[![API](https://img.shields.io/badge/API-%2Fv1%2Fsystemone%20wire--compatible-00d2ff.svg)](docs/api-reference.md)
[![No GPU](https://img.shields.io/badge/Hardware-CPU%20only-ff69b4.svg)](#reproducible-benchmarks)

<p align="center">
  <img src="static/playground-demo.gif" alt="ALR Playground demo: typed decisions, recipes, games, database explorer and route optimizer" width="900">
  <br/>
  <sub><b>ALR Playground</b> — typed decisions, games, databases and route optimization in one local UI.</sub>
</p>

## Positioning

| Goal | Positioning |
| :--- | :--- |
| Discovery | **Open-source alternative to JEV / TypeSafe AI**, with a wire-compatible `/v1/systemone` endpoint |
| Product identity | **Local-first typed AI decision engine** for agents that need fast, auditable structure |
| Long-term thesis | **AI that learns instead of repeatedly paying for inference** on routine decisions |

ALR is not an LLM wrapper and not a claim of artificial general intelligence. It is a Rust runtime that resolves structured decisions locally, verifies the result, and escalates to a teacher model only when the local policy is not ready.

> **"The LLM can teach the agent, but it does not need to control the agent permanently."**

## Quick Start

### 1. Start the API

```bash
# Option A — Docker Compose (ALR + Qdrant)
docker compose up -d

# Option B — Native Cargo (Windows, Linux, macOS)
cargo run --release -p alr-cli -- playground --port 3000

# Option C — Linux installer (asks [s/N] before enabling systemd autostart)
bash scripts/install-linux.sh
```

The API listens at `http://localhost:3000/v1/systemone`. The Playground is at `http://localhost:3000`. With no `ALR_PLAYGROUND_PASSWORD`, the server prints a generated password once at boot.

### 2. Create local credentials

```bash
printf 'ALR_PLAYGROUND_PASSWORD=%s\nALR_API_KEY=%s\n' \
  "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" >> .env
```

`ALR_API_KEY` protects the API with `Authorization: Bearer <token>`. If it is unset, the API runs in open/local mode for development; set it before exposing the service. Full options: [installation and credentials](docs/installation.md).

> 🤖 **Prefer an AI agent to install it?** The complete clone → build → credentials → API test → report prompt is in [docs/installation.md](docs/installation.md#-automated-installation-one-prompt-optional-service-and-auto-update).

### 3. Make a typed decision

```bash
curl -sS http://localhost:3000/v1/systemone \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $ALR_API_KEY" \
  -d '{
    "state": "Customer: my card was charged twice and I need a refund today.",
    "questions": {
      "urgent": {
        "type": "noul",
        "instructions": "Is the customer urgent?"
      },
      "department": {
        "type": "choice",
        "instructions": "Which team owns this?",
        "criteria": {
          "finance": "Payment or refund",
          "technical_support": "Bug or login",
          "sales": "Pricing"
        }
      },
      "severity": {
        "type": "score",
        "instructions": "Severity from 0 to 3",
        "criteria": ["Low", "Medium", "High", "Critical"]
      }
    }
  }'
```

The response contains one answer per primitive plus `latency_micros` and `model`:

```json
{
  "answers": {
    "urgent": { "type": "noul", "noul": 0.5, "confidence": 0.5 },
    "department": { "type": "choice", "choice": "finance", "confidence": 0.86 },
    "severity": { "type": "score", "score": 1.5, "confidence": 0.0 }
  },
  "latency_micros": 36,
  "model": "alr-systemone-native-v1"
}
```

A confidence of `0.5` or `0.0` is a signal, not a failure: route that decision to a stronger local rule, memory, or the optional teacher. Examples in Python, TypeScript and the JEV SDK are in the [compatibility guide](docs/compatibility.md#-drop-in-replacement-swap-jev-for-alr-in-10-seconds).

## Reproducible Benchmarks

Measured on **2026-11-27** with Rust 1.100.0, release build, on a **13th Gen Intel Core i7-13650HX (14C/20T), 63.7 GB RAM, Windows 11 Pro 10.0.26300**, loopback only. Full methodology and commands: [docs/benchmarks.md](docs/benchmarks.md).

| Measurement | Result |
| :--- | :--- |
| Internal rule/Q-table decision (`benchmark-vlm --iterations 1000`) | **2.0 µs p50** (mean 2.1 µs over 3 runs) |
| HTTP `/v1/systemone`, 10,000 requests, concurrency 1 | **0.35 ms p50**, 0.50 ms p95, 0.66 ms p99, 2,720.9 req/s |
| HTTP `/v1/systemone`, 10,000 requests, concurrency 50 | **10.03 ms p50**, 15.98 ms p95, 19.62 ms p99, 4,660.7 req/s |
| Engine time reported by `latency_micros` | **17–21 µs p50**, 30–33 µs p95 |
| Vector retrieval, mock store, 384d, 30 docs | Hit@1 **91.7%**, Hit@3 **100%**, MRR **0.958**, p50 **120 µs** |
| Failed requests | **0 / 20,000** across both HTTP runs |

```bash
# Reproduce the HTTP run (Node.js 18+, no dependencies)
node scripts/benchmark_http.mjs --url http://127.0.0.1:3000/v1/systemone \
  --token "$ALR_API_KEY" --requests 10000 --concurrency 50 --warmup 1000
```

The concurrency-50 run trades latency for throughput because one server process handles all requests. The concurrency-1 run is the better baseline for a single client call.

> **Do not compare engine microseconds with an HTTP round-trip.** `latency_micros` excludes JSON parsing, routing, authentication, serialization and OS scheduling. Compare ALR HTTP with JEV HTTP, or ALR engine time with remote model inference — never one with the other.

These numbers do **not** measure JEV Cloud. No controlled side-by-side benchmark against JEV was run, because that requires JEV credentials and a fixed region/plan.

## When You Still Need an LLM

ALR is designed for **structured, repeated or well-specified decisions**. It does not replace an LLM for open-ended work. A teacher model is still the right tool when:

- the intent, policy or entity is new (cold start), or the state is out of distribution;
- local confidence is below the configured threshold, or candidates conflict;
- the task needs multi-step planning, open-ended writing, code generation or broad world knowledge;
- a new domain, language or UI needs semantic calibration;
- the incoming phrasing is genuinely ambiguous.

After a teacher proposal is validated, the result can be crystallized into a local skill, rule or model. **Repeated validated cases can then run without an LLM; novel or low-confidence cases still escalate.** There is no guarantee that every future execution will avoid a teacher call.

In local-only mode, low-confidence cases return a best-effort answer or an explicit escalation; they do not silently call a cloud provider. Teacher calls happen only when `LLM_BASE_URL`/`LLM_API_KEY` or `ALR_TEACHER_URL` is configured and the confidence gate falls through.

## What ALR Does

- **Typed decisions on CPU** — `Choice`, `Noul` and `Score` with probabilities, confidence and Brier/entropy metrics; no GPU required.
- **Learning loop** — teacher-generated proposals are validated in a sandbox, then stored as governed skills, Q-tables or local models.
- **Hybrid memory** — SQLite WAL for state, audit and transitions; Qdrant for tenant-isolated semantic retrieval.
- **Real actions** — Chromium CDP browser automation, keyboard/mouse control, REST connectors, webhooks and approval gates.
- **Reliability controls** — idempotency keys, post-condition verification, loop detection, checkpoints, circuit breakers and safe abstention.
- **Agent coordination** — task graphs, blackboards, specialist roles, consensus and capability transfer.
- **Observability** — a local Playground with decision DAG, typed recipes, database explorer, games and trading cockpit.

The decision hierarchy is strict: deterministic safety rules → validated skills → episodic/procedural memory → local models → planner → LLM teacher → human approval → abstention. See [runtime internals](docs/runtime-internals.md).

## JEV Compatibility: What Matches and What Does Not

ALR targets the **wire format** of `POST /v1/systemone`:

- accepts `state`, `questions`, `criteria`, `type`, `instructions` and `temperature`;
- returns `answers` with `choice`, `noul`, `score`, `probabilities` and `confidence`, plus `latency_micros` and `model`;
- supports the three primitives and the Bearer authentication header.

It is **not** a byte-for-byte semantic replica of JEV, is not affiliated with or certified by TypeSafe AI, and has not been validated against JEV's hosted model. Clients that only depend on the wire shape can usually switch by changing the base URL; strict schema validators and prompts tuned to JEV's semantics should be tested first.

### Kit-JEV results

The repository includes a local run of the 100-app Kit-JEV catalog (`examples/kit-jev`):

| Check | Result |
| :--- | ---: |
| Apps in catalog | 100 (17 interactive works + 83 decision models) |
| Models executed on ALR | **83 / 83** |
| Runtime failures | **0** |
| Typed questions executed | **2,053** |
| Declared answer-key checks | **1,431** |
| Correct | **511** |
| Abstained (`Noul` = 0.5) | **527** |
| Incorrect | **393** |
| Coverage | **63.2%** (904 decided / 1,431) |
| Accuracy on decided answers | **56.5%** |
| Raw agreement (abstention counted as non-match) | **35.7%** |

This is **agreement with the answer key bundled in the kit**, not a parity score against JEV Cloud. A `Noul` probability of exactly 0.5 is treated as abstention and excluded from the accuracy denominator; it is never counted as a correct “yes”. The earlier `702 (49.1%)` figure counted those abstentions as true and varied between runs because tied `Choice` scores depended on `HashMap` order; both issues are fixed and the current result is deterministic.

```bash
# Verifies 83/83 models and the minimum question/key thresholds
cargo test -p alr-cli --test kit_jev_100_tests

# Returns the exact counts above as JSON (requires a running Playground)
curl -sS -X POST http://localhost:3000/api/v1/kit/test-all \
  -H "Authorization: Bearer $ALR_API_KEY"
```

### Known differences

- Local decisions use deterministic heuristics and calibration, not JEV's hosted inference; semantically different answers are expected.
- Responses include extra fields (`probabilities`, `confidence`, `legend`, `latency_micros`, `model`). Tolerant clients ignore them; strict decoders may not.
- ALR adds local endpoints, a Playground, tools, memory and agent loops that JEV Cloud does not provide.
- The 20 cookbook patterns and 15 recipes are local implementations inspired by the public patterns, not a guarantee of identical output.
- API authentication defaults to open/local mode when `ALR_API_KEY` is unset; production deployments must set it.

For migration examples and the full FAQ, see [docs/compatibility.md](docs/compatibility.md).

## How ALR Compares

| Dimension | JEV Cloud | ALR |
| :--- | :--- | :--- |
| Execution | Hosted API | Local Rust process on your CPU |
| Marginal cost per local decision | Provider plan | **$0.00** (hardware and operations are yours) |
| Optional teacher | — | Cloud LLM only when configured and needed |
| Data path | Requests go to the provider | Local by default; leaves only if a teacher is configured |
| Latency | Network + provider inference | Measured locally; see the table above |
| Memory and tools | API-only decisions | SQLite + Qdrant, browser, connectors, approvals |
| License | Proprietary | MIT / Apache-2.0 |

The table describes architecture, not a controlled performance comparison. Provider pricing, latency and terms change; verify them with the provider.

## Architecture at a Glance

```text
Novel / low-confidence state
        │
        ▼
  LLM teacher (optional)
        │ structured proposal
        ▼
  validation sandbox
        │ approved artifact
        ▼
  skill / rule / Q-table / local model
        │
        ▼
  local execution ──► post-condition verification
        │                         │
        └──── feedback ───────────┘
```

The Cargo workspace has 22 crates. The main layers are `alr-core` (types), `alr-memory` (SQLite/Qdrant), `alr-learning`, `alr-llm`, `alr-agent` (router and planner), `alr-models` (ONNX), `alr-browser`, `alr-connectors`, `alr-world`/`alr-spatial`/`alr-environment`/`alr-transfer`, `alr-improvement`, `alr-multiagent`, `alr-games`, `alr-validation`, `alr-sandbox`, `alr-snake`, `alr-mcp` and `alr-cli`. The full crate table and mind maps are in [runtime internals](docs/runtime-internals.md#-complete-cargo-workspace-structure-22-crates).

## Known Limitations

- **Semantic accuracy is not JEV parity.** Kit agreement is 56.5% on decided answers with 63.2% coverage on the bundled key; production domains need their own evaluation.
- **No controlled JEV comparison.** Cloud pricing and latency are not benchmarked here.
- **Confidence is not a formal posterior.** Abstention below the threshold is a safeguard, not calibrated Bayesian certainty.
- **Fast competitive games and continuous audio** are outside the tested scope.
- **Kernel anti-cheat is not bypassed.** ALR uses screen, keyboard and mouse only.
- **Local-first is not a compliance certificate.** ALR does not certify LGPD, GDPR or SOC 2; data residency depends on your deployment and teacher configuration.

More evidence and gate status: [operations and evidence](docs/operations.md).

## Documentation

| Document | Contents |
| :--- | :--- |
| [Installation, credentials and updates](docs/installation.md) | Docker/Cargo/ARM install, `.env`, agent prompts, autostart and update flows |
| [Reproducible benchmarks](docs/benchmarks.md) | Hardware, commands, 10k-request results, `oha` reproduction and caveats |
| [JEV compatibility and FAQ](docs/compatibility.md) | Wire format, Kit-JEV results, differences, migration FAQ and positioning |
| [Runtime architecture](docs/runtime-internals.md) | Mind maps, decision hierarchy, memory, learning loop and 22 crates |
| [Playground and onboarding](docs/playground.md) | Three-minute quickstart, guided tutorials and web cockpit |
| [Operations and evidence](docs/operations.md) | CLI, MCP, metrics by evidence level, acceptance gates and governance |
| [API reference](docs/api-reference.md) | REST endpoints, `/v1/systemone`, recipes, domains, trading desk and MCP |
| [Cookbooks reference](docs/cookbooks-reference.md) | The 20 cookbook patterns and Smart Home demo |
| [Demo catalog](README_DEMOS.md) | 35+ use cases, screenshots and 50 CLI demonstrations |
| [System 1 skill](skills/alr-systemone/SKILL.md) | Agent-facing guide for typed decisions |

## Contributing and License

```bash
cargo test --workspace
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

Issues and pull requests are welcome. Please keep claims reproducible: include the command, hardware and raw result when changing benchmark or accuracy numbers.

Dual-licensed under [MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE).
