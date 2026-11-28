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
[![Internal decision](https://img.shields.io/badge/Internal%20decision-2.0%20%C2%B5s%20measured-blueviolet.svg)](#reproducible-benchmarks)
[![API](https://img.shields.io/badge/API-%2Fv1%2Fsystemone%20wire--compatible-00d2ff.svg)](docs/api-reference.md)
[![No GPU](https://img.shields.io/badge/Hardware-CPU%20only-ff69b4.svg)](#reproducible-benchmarks)

<p align="center">
  <img src="static/playground-demo.gif" alt="ALR Playground demo: typed decisions, recipes, games, database explorer and route optimizer" width="900">
  <br/>
  <sub><b>ALR Playground</b> — typed decisions, games, databases and route optimization in one local UI.</sub>
</p>

## Why ALR?

Most agents today ask a model to answer questions that are structurally simple: which queue does this ticket belong to, is this action reversible, how severe is this case. Those questions are cheap to define and expensive to ask a hosted model millions of times. ALR exists to move that traffic to a local, typed decision path that you can measure, audit and version.

- **You get a typed answer, not a paragraph.** `Choice`, `Noul` and `Score` return a value, a probability distribution and a confidence you can branch on.
- **The decision stays on your machine.** Loopback by default; the network is only used if you configure a teacher.
- **You can see why.** Each answer carries the evidence that produced it, and exactly `0.5` means "I do not know" instead of a coin-flip answer.
- **Repeated decisions can become local knowledge.** Validated examples are promoted into governed skills — a teacher proposes, validation decides.
- **You keep the escape hatch.** Low confidence, novelty or conflict escalate to a teacher or a human instead of guessing silently.

ALR is not an LLM wrapper and not a claim of general intelligence. It is a Rust runtime for structured decisions, and the JEV-compatible `/v1/systemone` endpoint is one way to adopt it (useful if you already use JEV/TypeSafe, but not the reason to pick it).

> **"The LLM can teach the agent, but it does not need to control the agent permanently."**

## Quick Start

### 1. Prerequisites

Rust 1.80+ (the pinned toolchain is `1.100.0`), Git, and optionally Docker for Qdrant. No GPU and no model download are required for the typed decisions.

### 2. Clone

```bash
git clone https://github.com/dilneiss/alr.git
cd alr
```

### 3. Create local credentials (only if they do not exist)

Credentials must exist **before** the server starts, otherwise the first boot generates its own playground password and your shell has nothing to send.

```bash
# Bash / Git Bash / macOS / Linux
if [ ! -f .env ]; then
  printf 'ALR_PLAYGROUND_PASSWORD=%s\nALR_API_KEY=%s\n' \
    "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" > .env
fi
set -a; . ./.env; set +a
```

```powershell
# PowerShell
if (-not (Test-Path .env)) {
  $bytes = [byte[]]::new(56)
  [System.Security.Cryptography.RandomNumberGenerator]::Fill($bytes)
  $hex = -join ($bytes | ForEach-Object { $_.ToString("x2") })
  "ALR_PLAYGROUND_PASSWORD=$($hex.Substring(0,48))" | Set-Content .env
  "ALR_API_KEY=$($hex.Substring(48))" | Add-Content .env
}
Get-Content .env | ForEach-Object {
  if ($_ -match '^([^=]+)=(.*)$') { Set-Item -Path "env:$($matches[1])" -Value $matches[2] }
}
```

Both snippets skip the file when it already exists, so rerunning never overwrites a credential or duplicates a line. `ALR_API_KEY` protects the API with `Authorization: Bearer <token>`; without it the server runs in open/local mode and binds to loopback only. Full options: [installation and credentials](docs/installation.md).

> 🤖 **Prefer an AI agent to install it?** The complete clone → build → credentials → API test → report prompt is in [docs/installation.md](docs/installation.md#-automated-installation-one-prompt-optional-service-and-auto-update).

### 4. Start the runtime

```bash
# Native (Windows, Linux, macOS)
cargo run --release -p alr-cli -- playground --port 3000

# Or Docker Compose (ALR + Qdrant)
docker compose up -d
```

### 5. Health check

```bash
curl -sS http://127.0.0.1:3000/health
```

### 6. First decision (validated domain)

This state spells out the predicate, so all three primitives answer. The numbers below are the real output of `cargo run --release -p alr-cli --example first_decision`.

```bash
curl -sS http://127.0.0.1:3000/v1/systemone \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $ALR_API_KEY" \
  -d '{
    "state": "Cliente: cancela a fatura duplicada do pedido A1042. Cobrança repetida no cartão, valor de R$ 189,90.",
    "questions": {
      "irreversible": {
        "type": "noul",
        "instructions": "O que a pessoa pediu apaga, cancela ou exclui algo que não dá para desfazer?"
      },
      "department": {
        "type": "choice",
        "instructions": "Qual equipe resolve?",
        "criteria": {
          "financeiro": "cobrança, fatura, estorno, pagamento",
          "logistica": "entrega, transporte, prazo",
          "suporte": "erro, acesso, senha"
        }
      },
      "severity": {
        "type": "score",
        "instructions": "Gravidade de 0 a 3",
        "criteria": ["sem impacto", "impacto leve", "impacto médio", "impacto alto e cobrança duplicada"]
      }
    }
  }'
```

```json
{
  "answers": {
    "irreversible": { "type": "noul", "noul": 0.87 },
    "department": {
      "type": "choice", "choice": "financeiro", "confidence": 0.99,
      "probabilities": { "financeiro": 1.0, "logistica": 0.0, "suporte": 0.0 }
    },
    "severity": { "type": "score", "score": 2.81, "confidence": 0.90 }
  },
  "model": "alr/typed-judge-1.13",
  "provider": "ALR System 1"
}
```

### 7. See abstention work

Remove the predicate from the first question (`"A pessoa pediu algo arriscado?"`) and the same engine returns `noul: 0.5` instead of inventing an answer. That is the intended behaviour: `0.5` means "insufficient or conflicting evidence", and it is never scored as a correct answer. Route it to a stronger rule, memory, a teacher or a human.

### 8. Open the Playground

`http://localhost:3000` — decision DAG, typed recipes, database explorer and the Kit-JEV runner.

Examples in Python, TypeScript and the JEV SDK are in the [compatibility guide](docs/compatibility.md#-drop-in-replacement-swap-jev-for-alr-in-10-seconds).

## Reproducible Benchmarks

- **Date:** 2026-11-27 · **Rust:** 1.100.0 · **Profile:** release
- **Hardware:** 13th Gen Intel Core i7-13650HX (14C/20T), 63.7 GB RAM, Windows 11 Pro 10.0.26300, loopback only
- **Commit:** `5e8dc46` · **V4 worktree snapshot:** `5e8dc46f2a2b-f8d4021c22c273ea843324a3` (`scripts/snapshot_id.sh`; a bare Git SHA does not identify a dirty tree)
- **Raw artifacts:** `data/audit/` (`v3-latency.json`, `v3-http-c{1,10,50,100}.json`, `v3-dev.json`, `v3-validation.json`, `v3-historical-holdout.json`, `v3-bounded-memory.json`, `learning-benchmark.json`) and `models/calibration/` for the fitted calibrators

| Measurement | Path | Result |
| :--- | :--- | :--- |
| Deterministic rule/Q-table decision (`benchmark-vlm --iterations 1000`) | Snake policy | **2.0 µs p50** (mean 2.1 µs over 3 runs) |
| Typed `noul` question, Kit catalog | `/v1/systemone` engine | **25 µs p50**, 72 µs p95 |
| Typed `choice` question, Kit catalog | `/v1/systemone` engine | **78 µs p50**, 150 µs p95 |
| Typed `score` question, Kit catalog | `/v1/systemone` engine | **21 µs p50**, 49 µs p95 |
| Multi-question request, Kit catalog | `/v1/systemone` engine | **478 µs p50**, 1.15 ms p95 |
| Cold start (first evaluation) | `/v1/systemone` engine | **219 µs** |
| HTTP `/v1/systemone`, 3,000 requests, concurrency 1 | end to end | **0.43 ms p50**, 0.62 ms p95, 0.86 ms p99, 2,166 req/s |
| HTTP `/v1/systemone`, 5,000 requests, concurrency 50 | end to end | **11.24 ms p50**, 17.39 ms p95, 20.78 ms p99, 4,159 req/s |
| Engine time reported by `latency_micros` | HTTP response | **17–21 µs p50**, 30–33 µs p95 |
| Vector retrieval, mock store, 384d, 30 docs | memory | Hit@1 **91.7%**, Hit@3 **100%**, MRR **0.958**, p50 **120 µs** |
| Failed requests | HTTP | **0 / 16,000** across all four concurrency levels (3,000 / 5,000 / 4,000 / 4,000) |

### Semantic layer (V4, opt-in)

Real ONNX inference on CPU. The runtime still installs and runs without any model
weights; these numbers only apply when `alr models download` has been run explicitly.

| Measurement | Path | Result |
| :--- | :--- | :--- |
| e5-small batch, 32 short texts | semantic encoder | 653 ms p50 (≈20.4 ms per text) |
| MiniLMv2-L6 NLI, one premise/hypothesis | entailment | 39.2 ms p50, 77.8 ms p95 |
| `POST /v1/systemone` with calibration, 300 requests | end to end | **1.21 ms p50**, 13.80 ms p95 |
| Semantic ranking on Kit `Choice` | dev 485 checks | **28.2%** vs 53.0% lexical — **rejected** as a default |
| NLI escalation on Kit `Noul` | dev 416 checks | coverage 76.2% (v4 stripped prop/criteria) → 86.3% vs 77.9% full-input V3 baseline — **not promoted** |

The semantic models do not improve these decisions; the measurements and the diagnosis are in
`docs/reports/v4-semantic-ablation.md`. They are documented as available, not adopted.

**The 2 µs figure is the deterministic Snake rule/Q-table path, not semantic inference.** The typed engine that reads instructions, extracts predicates and ranks options costs tens of microseconds per question and hundreds of microseconds per multi-question request. Treating those as the same number would be misleading.

All rows were measured on the current tree on 2026-11-27, 0 failed requests. Throughput at concurrency 1 fell from 2,720 to 2,166 req/s because `Noul` now extracts predicates instead of matching a fixed vocabulary; saturated throughput fell 10.7%. The server, not the engine, is the bottleneck under concurrency (engine p50 stays at 18 µs while wall p50 is 11 ms). Full detail in `docs/reports/v3-performance.md`.

```bash
# Typed engine latency per primitive (release)
cargo run --release -p alr-cli --example latency_profile -- --json
```

**Limitations of these numbers:** one machine, one OS, no `taskset`/CPU pinning, no NUMA isolation; HTTP runs are loopback with no TLS and no rate limiting; the Kit requests are small documents, not long contracts; nothing here measures JEV Cloud, because that needs credentials and a fixed region/plan.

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
| Correct | **758** |
| Abstained (`Noul` = 0.5) | **140** |
| Incorrect | **533** |
| Coverage | **90.2%** (1,291 decided / 1,431) |
| Accuracy on decided answers | **58.7%** |
| Raw agreement (abstention counted as non-match) | **53.0%** |

By primitive: `choice` 390/724 (53.9%), `noul` 290/615 with 77.2% coverage (61.1% on decided), `score` 78/92 (84.8%).

This is **agreement with the answer key bundled in the kit**, not a parity score against JEV Cloud, and not independent evidence of generalization: the Kit is the public compatibility reference and its questions were used to develop the predicate extraction. The independent-looking number is the **historical holdout** in the next table, which has already been consulted once during a previous round and is labelled that way.

| Frozen split (SHA-256 manifest, `data/splits/kit-jev-v1.json`) | Baseline | After cognitive evolution |
| :--- | ---: | ---: |
| Development (54 apps, 967 checks) — correct | 341 | **511** |
| Development — accuracy on decided | 55.4% | **58.4%** |
| Development — coverage | 63.6% | **90.5%** |
| Holdout (29 apps, 464 checks) — correct | 170 | **247** |
| Holdout — accuracy on decided | 58.8% | **59.4%** |
| Holdout — coverage | 62.3% | **89.7%** |
| Holdout — raw agreement | 36.6% | **53.2%** |

A `Noul` probability of exactly 0.5 is treated as abstention and excluded from the accuracy denominator; it is never counted as a correct “yes”. The earlier `702 (49.1%)` figure counted those abstentions as true and varied between runs because tied `Choice` scores depended on `HashMap` order; both issues are fixed and the current result is deterministic across cold processes.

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

The Cargo workspace has 23 crates. The main layers are `alr-core` (types), `alr-memory` (SQLite/Qdrant), `alr-learning`, `alr-llm`, `alr-agent` (router and planner), `alr-models` (learners, calibration, external datasets, compiled store), `alr-semantic` (CPU ONNX encoders and NLI), `alr-browser`, `alr-connectors`, `alr-world`/`alr-spatial`/`alr-environment`/`alr-transfer`, `alr-improvement`, `alr-multiagent`, `alr-games`, `alr-validation`, `alr-sandbox`, `alr-snake`, `alr-mcp` and `alr-cli`. The full crate table and mind maps are in [runtime internals](docs/runtime-internals.md#-complete-cargo-workspace-structure-22-crates).

## Known Limitations

- **Semantic accuracy is not JEV parity.** Kit agreement is 58.7% on decided answers with 90.2% coverage, and 59.4% on the independent frozen holdout; the 75%/85%/95% accuracy targets were **not** met. Production domains need their own evaluation.
- **Confidence is calibrated, not fixed.** Raw ECE on decided answers was 22.6% (dev); the versioned temperature calibrators in `models/calibration/` bring it to **11.5% dev, 14.7% validation, 13.2% historical holdout**. Errors above 0.80 confidence fall from 205/547 to 44/169 on dev. That is better, not solved: the 10% target was missed, `choice` remains at 53% accuracy, and calibration changes reliability, not correctness.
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
| [Runtime architecture](docs/runtime-internals.md) | Mind maps, decision hierarchy, memory, learning loop and 23 crates |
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
