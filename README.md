<div align="center">
  <img src="static/alr-logo.webp" alt="Autonomous Learning Runtime (ALR) Logo" width="180" />
  <h1>Autonomous Learning Runtime (ALR)</h1>
  <h3><strong>A local-first AI decision runtime that compiles validated knowledge into fast, reusable Rust-native inference.</strong></h3>
  <p><em>Learn once. Decide locally.</em> Open-source typed decision runtime (<code>Choice</code>, <code>Noul</code>, <code>Score</code>) that turns validated feedback into compact Rust binary classifiers executing on local CPU in microseconds &mdash; with ONNX optional, explicit open-world abstention, drift self-correction, and wire-compatible <code>/v1/systemone</code> JEV support.</p>
</div>

[![CI](https://github.com/dilneiss/alr/actions/workflows/ci.yml/badge.svg)](https://github.com/dilneiss/alr/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/License-MIT%2FApache--2.0-green.svg)](LICENSE-MIT)
[![Rust](https://img.shields.io/badge/Rust-stable%20(verified%201.98.1)-blue.svg)](https://www.rust-lang.org)
[![Minimal Binary](https://img.shields.io/badge/ONNX--free%20binary-23.39%20MB-success.svg)](docs/reports/v6-production-certification.md)
[![Multi-Skill p50](https://img.shields.io/badge/Multi--skill%207--head-36%20%C2%B5s%20p50-blueviolet.svg)](docs/reports/v6-production-certification.md)
[![API](https://img.shields.io/badge/API-%2Fv1%2Fsystemone%20wire--compatible-00d2ff.svg)](docs/api-reference.md)
[![Hardware](https://img.shields.io/badge/Execution-CPU%20only%20%2F%20local--first-ff69b4.svg)](docs/reports/v6-final-report.md)

<p align="center">
  <img src="static/learning-lab-v2.png" alt="ALR V6 Learning Lab V2: Knowledge Acquisition, Int8 Compression, Open-World OOD Probe and Inspector" width="900">
  <br/>
  <sub><b>ALR V6 Learning Lab V2</b> — continuous knowledge acquisition, byte-bounded compilation, open-world OOD testing and live inspection in one local UI (minimal ONNX-free build).</sub>
</p>

## 1. The Problem: Why Repeated Teacher Calls Break Economics and Latency

Production agents spend the majority of their inference budget repeating bounded, repeatable decisions: routing incoming tickets into known queues, testing structured policy predicates, scoring ordinal risk, and rejecting unfamiliar requests before downstream side effects execute.

Calling a frontier LLM—or even running dense transformer embeddings on CPU (`5.3–5.6 ms` p50 and `~932 MB` of weights)—for every routine decision adds unnecessary latency, operational cost, and blast radius.

ALR enforces a strict cognitive separation:
> **"The LLM can teach the agent, but it does not need to control the agent permanently."**

ALR captures validated decisions, distills or compiles them into compressed Rust-native `ALRCS1` artifacts (`f16` / `int8`), monitors confidence and concept drift locally, escalates only genuine novelty or ambiguity, and **never promotes probabilistic confidence to action authorization** (`action_authorized` is always `false`).

## 2. Knowledge Compilation Demo (`Learn once. Decide locally.`)

Run the end-to-end flagship demonstration directly without ONNX models or external cloud keys:

```bash
cargo run -p alr-cli --release --example v6_flagship_demo
```

Measured output from [v6-flagship-demo.json](data/audit/v6/v6-flagship-demo.json):

1. **Cold-start unknown input** (`cold_start_abstained = true`) abstains rather than guessing.
2. **Feedback & knowledge compilation** trains and compiles the local student (`11,544 B` raw weights -> `25,951 B` persisted `SparseInt8` container) in **`5.96 ms`**.
3. **Persistence & restart reload** restores **`2` active verified skills** (`reloaded_skills_count = 2`).
4. **Repeat decision & OOD rejection** serves matching queries (`card_fraud_freeze`) in **`64 µs` p50** with **`0` ONNX calls**, rejects out-of-distribution inputs (`ood_rejected = true`), and keeps `action_authorized = false`.

- **Learning Lab UI & Workflow:** Start `alr playground`, open Learning Lab V2 ([screenshot above](static/learning-lab-v2.png)), and step through *Baseline -> Add Example -> Train -> Compile -> Activate -> Eval Held-Out + OOD -> Inspect Knowledge -> Reload Disk*.
- **SDK & API examples:** Tested live against the minimal ONNX-free binary across [cURL](examples/integrations/curl/requests.sh), [Python REST & MCP](examples/integrations/python/client.py), [TypeScript REST & MCP](examples/integrations/typescript/client.ts), [PHP](examples/integrations/php/client.php), [Laravel](examples/integrations/php/AlrDecisionService.php), and [Rust CLI](examples/integrations/rust/client.rs).

## 3. Quick Start

### Toolchain & MSRV Note

- **Verified toolchain:** `rustc 1.98.1 (48a229cea 2026-09-01)` on Windows `x86_64` (20 logical CPUs); [ci.yml](.github/workflows/ci.yml) runs `dtolnay/rust-toolchain@stable`.
- **MSRV policy:** `Cargo.toml` does not pin a `rust-version` field; recent stable Rust toolchains are expected.
- **No GPU and zero model downloads required** for core deterministic, sparse, compressed, and Learning Lab workflows.

### Build & Run (Minimal ONNX-Free Binary)

```bash
git clone https://github.com/dilneiss/alr.git
cd alr

# Minimal release binary (23.39 MB on Windows x64, 0 ONNX crates in dependency graph)
cargo build --release --locked -p alr-cli --bin alr --no-default-features --target-dir target/minimal-release
```

### Credentials & Server Boot (Before First Launch)

```bash
# Bash (skip if .env already exists)
if [ ! -f .env ]; then
  printf 'ALR_PLAYGROUND_PASSWORD=%s\nALR_API_KEY=%s\n' \
    "$(openssl rand -hex 24)" "$(openssl rand -hex 32)" > .env
fi
set -a; . ./.env; set +a
```

```powershell
# PowerShell (skip if .env already exists)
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

Start the runtime locally (loopback only by default):

```bash
# Minimal ONNX-free server
./target/minimal-release/release/alr playground --port 3000

# Or full workspace default build + optional Docker/Qdrant
cargo run --release -p alr-cli -- playground --port 3000
```

Health check:

```bash
curl -sS http://127.0.0.1:3000/health
```

### Optional Semantic ONNX Acquisition (Explicit Opt-In Only)

Semantic models are **never** bundled in git and **never** downloaded implicitly. To enable local `e5-small` / `minilmv2-l6-mnli` ONNX paths (`~932 MB` total):

```bash
cargo run --release -p alr-cli -- models list
cargo run --release -p alr-cli -- models download e5-small
cargo run --release -p alr-cli -- models verify
```

Full setup reference: [docs/installation.md](docs/installation.md).

## 4. Core Typed Primitives (`Choice`, `Noul`, `Score`)

ALR exposes three typed primitives with explicit uncertainty (`noul = 0.5`), calibrated confidence (`multiclass_temp`), and strict safety boundaries:

- **`Choice`** — Single or composed multi-skill classification (`ALRCS1` `f32`/`f16`/`int8` + background rejection class + OVR & support density guards).
- **`Noul`** — Three-valued Kleene (`true`, `false`, `0.5` ungrounded abstention) predicate evaluator ([noul_predicates.rs](crates/alr-models/src/noul_predicates.rs)) achieving **`18/18` (`100%`)** on structured expressions (`4/4` exact ungrounded abstentions, `0` false accepts), plus binary domain classifiers (`87.80%` on ASSIN 2 validation).
- **`Score`** — Ordinal cumulative-link predictor refined with PAVA isotonic calibration ([ordinal scoring report](docs/reports/v6-adaptive-runtime.md)), cutting ASSIN 2 5-level STS error from `MAE 1.922 -> 0.385` (`Spearman 0.807`, `Exact 74.2%`, `Within +/-1 96.0%`).

<details>
<summary>Sample <code>POST /v1/systemone</code> request &amp; response (validated domain)</summary>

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

</details>

## 5. External Benchmark Results (V4 -> V5 -> V6 Validation Evidence)

All accuracy numbers below are measured on **development or validation splits**; isolated `final_test` partitions (`3,080` Banking77, `5,500` CLINC150, `2,448` ASSIN 2) remain locked for maintainer single-shot evaluation via `alr final-eval` ([v6-final-evaluation-protocol.md](docs/reports/v6-final-evaluation-protocol.md)).

| Benchmark / Suite | Metric Scope | V4 Baseline | V5 Baseline (Validation) | V6 Measured (Validation) | Evidence Artifact |
|---|---|---:|---:|---:|---|
| **Banking77** (77 intents) | SparseKD (`f32`) / `f16` 75% | — | **90.71%** (1,572 val) | **90.71%** / **90.52%** (`7.10 MB`, `10x` load) | [v6-knowledge-compression.json](data/audit/v6/v6-knowledge-compression.json) |
| **CLINC150** (150 intents) | SparseKD (`f32`) / `int8` 50% | — | **94.67%** (1,500 val) | **94.67%** / **93.13%** (`12.86 MB`, `23.3x` load) | [v6-knowledge-compression.json](data/audit/v6/v6-knowledge-compression.json) |
| **Multi-Skill Near-Topic FAR** | Banking77 7-skill sibling OOD | — | `24.36%` | **`3.01%`** (`81.3%` cov) / **`5.37%`** (`85.8%` cov) | [v6-open-world.json](data/audit/v6/v6-open-world.json) |
| **CLINC150 Open-World FAR** | 50 validation OOS probes | — | `20.0%–26.0%` | **`10.0%`** (`91%` cov), `6.0%@90%TPR` (`0.968` AUROC) | [v6-open-world.json](data/audit/v6/v6-open-world.json) |
| **Low-Shot Selective KD** | `1..50` shots x 3 seeds | — | Failed (neg transfer) | **0/18 neg runs** CLINC (`+7.31%..+8.82%`), B77 `+5.47%` (10-shot) | [v6-low-shot-distillation.json](data/audit/v6/v6-low-shot-distillation.json) |
| **Longitudinal Learning** | 5 batches (`30 -> 150` intents) | — | Not run | **`79.2%`** (`92.1%` cov, `82%` B0 ret, `-26.9%` oracle calls) | [v6-continuous-learning.json](data/audit/v6/v6-continuous-learning.json) |
| **Retention @ 4 MB Total** | Store+Model+Meta `<= 4 MB` | — | Budget-unchecked | **`86.5%` fwd / `87.4%` rev** (`5.2%/4.4%` fgt; vs FIFO `82.9%`) | [v6-retention-budgets.json](data/audit/v6/v6-retention-budgets.json) |
| **ASSIN 2 (pt-BR)** | Binary entailment / 5-level STS | NLI `0.603` AUC | `87.80%` (`0.951` AUC) | STS PAVA **`MAE 0.385, rho 0.807, Exact 74.2%`** | [v6-score-ordinal.json](data/audit/v6/v6-score-ordinal.json) |
| **Calibration Stress Stability** | Disjoint `fit -> select -> eval` | `14.7%` Kit val | `0.86%–2.4%` ECE | `multiclass_temp` **`0.0099–0.0204` ECE** (`0` rank changes) | [v6-calibration-robustness.json](data/audit/v6/v6-calibration-robustness.json) |

## 6. Performance: Exact Path Separation (Measured vs Reference)

ALR never mixes Snake/heuristic microseconds with dense transformer timing. All numbers below identify their exact round, engine path, hardware (`13th Gen i7-13650HX`, 20 logical CPUs, Windows `x86_64`), and workload:

| Engine / Runtime Path | Round | Measurement Summary | ONNX Calls | Source |
|---|---|---|---:|---|
| Snake rule / Q-table deterministic policy | V3/V4 | **`2.0 µs p50`** | 0 | [v3-performance.md](docs/reports/v3-performance.md) |
| HTTP `POST /v1/systemone` (`c=1` / `c=50`) | V3/V4 | **`0.43 ms p50` (2,166 req/s)** / `11.24 ms p50` (4,159 req/s) | 0 | [docs/benchmarks.md](docs/benchmarks.md) |
| Sparse classifier baseline (60k features / perf bench) | V5 | **`69 µs p50`**, **`11,397 req/s`** | 0 | [v5-perf-bench.json](data/audit/v5/v5-perf-bench.json) |
| Single-model 3-run median (`B77 i8` / `CLINC f32` / `i8`) | **V6** | **`48 µs`** (`16,712 req/s`) / **`68 µs`** (`12,910 req/s`) / **`69 µs`** (`12,676 req/s`) | 0 | [v6-performance-certification.json](data/audit/v6/v6-performance-certification.json) |
| Multi-skill 7-head (`IndexedSharedSkillBank` column-CSR) | **V6** | **`36 µs p50`**, `109 µs p95`, **`21,367 req/s`** (down from `216 µs`) | 0 | [v6-performance-certification.json](data/audit/v6/v6-performance-certification.json) |
| Real CPU ONNX `e5-small` single query (warm / cold load) | **V6** | **`5.34–5.62 ms p50`** (`168–185 req/s`, cold load `1,684 ms`) | `1.0 / query` | [v6-adaptive-runtime.json](data/audit/v6/v6-adaptive-runtime.json) |
| Adaptive cascade + `33.3%` repeat cache (live ONNX) | **V6** | **`115–140 µs p50`**, **`428–433 req/s`**, **`0.0%` CLINC OOS FAR** | `0.37–0.42 / q` | [v6-adaptive-runtime.json](data/audit/v6/v6-adaptive-runtime.json) |
| **Teacher break-even vs always-E5 ONNX** | **V6** | Sparse breaks even on **total CPU** around **`~100k` queries** (`~16k` marginal); cloud `$0.15/$2.50` comparisons are **reference estimates, not measured cloud runs** | 0 at serve | [v6-teacher-economics.json](data/audit/v6/v6-teacher-economics.json) |

## 7. Knowledge Lifecycle & Governance Workflow

```text
initialize -> import examples -> train shadow candidate -> compile ALRCS1 -> validate (fit/select/eval)
    ^                                                                               |
    |                                                                               v
rollback / revoke <--- drift / OOD guard <--- monitor <--- decide (fast path) <--- activate (atomic swap)
```

- **Concurrent & Crash Safety ([v6_security_certification_tests.rs](tests/v6_security_certification_tests.rs)):** Atomic reader snapshots survive concurrent promotion/rollback/revocation; `.part` incomplete writes and mismatched SHA-256 checksums fail closed; stale calibration degrades gracefully; payloads `>2 MB` and burst requests enforce HTTP `413` / `429` / timeout cancellation.
- **Drift Self-Correction ([drift.rs](crates/alr-models/src/drift.rs)):** Across 8 interleaved drift scenarios ([v6-drift-self-correction.json](data/audit/v6/v6-drift-self-correction.json)), `DriftDetector` records **`0` pre-shift false alarms**, flags shift within `2–15` steps, recovers holdout accuracy (`72%–94%`), and automatically **rolls back regressive or OOD-unsafe shadow candidates**.

## 8. Architecture (`23` Workspace Crates)

```text
Incoming state + typed questions
        │
        ▼
[ TrustBoundary & HTTP Limits ] ──► Deterministic Rules / KleeneExpr Noul (18/18 exact, 0.5 abstain)
        │
        ▼
[ IndexedSharedSkillBank (CSR) ] ──► 36–69 µs local match? ──(yes, calibrated pass)──► Typed Answer ($0, 0 ONNX)
        │ (uncertain / high background logit margin / drift warning)
        ▼
[ Optional ONNX (e5/MiniLM) or External Teacher ] ──► Escalation Decision (action_authorized = false)
        │ validated feedback / replay buffer
        ▼
[ Hard-Negative KD + ALRCS1 Compiler ] ──► Disjoint Calibrator + Shadow Gate ──► Atomic Activate / Auto-Rollback
```

The workspace contains **23 crates** (`Cargo.toml`): core & memory (`alr-core`, `alr-memory`, `alr-learning`, `alr-llm`), perception & execution (`alr-perception`, `alr-execution`, `alr-browser`, `alr-connectors`, `alr-sandbox`), cognitive runtime & compiled ML (`alr-agent`, `alr-models`, `alr-semantic`, `alr-validation`, `alr-improvement`, `alr-transfer`, `alr-multiagent`, `alr-world`, `alr-spatial`, `alr-environment`), domains & demos (`alr-games`, `alr-snake`), and interfaces (`alr-mcp`, `alr-cli`).

## 9. Compatibility & Live Verified Integrations

- **JEV Wire Compatibility:** Targets `POST /v1/systemone` (`state`, `questions`, `criteria`, `type`, `instructions`, `temperature` -> `answers`, `confidence`, `probabilities`, `latency_micros`). Not affiliated with TypeSafe AI and not semantic parity ([docs/compatibility.md](docs/compatibility.md)). Kit-JEV v2 non-structured open lexical checks currently score `51.5%` raw Noul / `80.3%` dev Score.
- **Live SDK Verification ([v6-polyglot-verification.json](data/audit/v6/v6-polyglot-verification.json)):** Executed directly against live loopback `--no-default-features` `alr playground` and `alr mcp`:
  - Python REST + MCP ([client.py](examples/integrations/python/client.py))
  - TypeScript REST + MCP ([client.ts](examples/integrations/typescript/client.ts))
  - PHP & Laravel Service ([client.php](examples/integrations/php/client.php), [AlrDecisionService.php](examples/integrations/php/AlrDecisionService.php))
  - cURL & Rust ([requests.sh](examples/integrations/curl/requests.sh), [client.rs](examples/integrations/rust/client.rs))

## 10. Known Limitations & Unverified Claims

1. **`final_test` / `sealed_final` awaiting maintainer execution:** `dev` & `validation` sets cannot replace held-out final test verification (`3,080` / `5,500` / `2,448`). Run `alr final-eval` on [submission-manifest.json](models/frozen/v5/submission-manifest.json).
2. **Platform builds & tools not locally run on Windows:** Linux `x86_64`, Linux `ARM64`, and macOS `ARM64` release artifacts are defined in [ci.yml](.github/workflows/ci.yml) and [release.yml](.github/workflows/release.yml) but only Windows `x86_64` ran locally (`23.39 MB` ONNX-free + 391-crate CycloneDX 1.5 / SPDX 2.3 SBOMs). `cargo-audit`, `cargo-deny`, and a Docker daemon container build did not execute on this host.
3. **Open-world lexical blind spots:** Controlled short ambiguous probes (`40%` FAR) and paraphrased negations (`25%` FAR) remain brittle without NLI/teacher escalation.
4. **Cold uncached escalation rate:** With uncalibrated raw probabilities vs strict `0.72`/`0.75` thresholds, `55%–63%` of unique cold requests escalate to `e5-small` ONNX (`~4.6 ms p50`) unless paired with repeat caching or `multiclass_temp` calibration.
5. **Advisory confidence only:** `action_authorized` is hardcoded `false` in decision outputs; deterministic policy gates must authorize side effects independently.

## 11. Documentation

### V6 Research & Certification Reports

| Report | Topic |
|---|---|
| [v6-final-report.md](docs/reports/v6-final-report.md) | Executive synthesis & explicit answers to Q1–Q10 |
| [v6-final-evaluation-protocol.md](docs/reports/v6-final-evaluation-protocol.md) | V5 freeze manifest, comparability audit & `final_test` handoff |
| [v6-open-world-recognition.md](docs/reports/v6-open-world-recognition.md) | Quantile OOD gating (`3.01%` near-topic FAR) & hierarchical routing |
| [v6-continuous-learning.md](docs/reports/v6-continuous-learning.md) | `1..50` shot curriculum KD & 5-batch continuous learning |
| [v6-knowledge-compression.md](docs/reports/v6-knowledge-compression.md) | `ALRCS1` Pareto curve (`73%–87%` reduction) & isolated revocation |
| [v6-retention-and-drift.md](docs/reports/v6-retention-and-drift.md) | Strict `64 KB..16 MB` memory budgets & 8-scenario drift recovery |
| [v6-adaptive-runtime.md](docs/reports/v6-adaptive-runtime.md) | Kleene `Noul`, PAVA `Score`, live ONNX cascade & break-even |
| [v6-production-certification.md](docs/reports/v6-production-certification.md) | Disjoint calibration, `36 µs` CSR perf, security, live SDKs & SBOM release |

### Reference & Operations Docs

- [Evolution Tracker](docs/EVOLUTION_TRACKER.md) · [Installation & Credentials](docs/installation.md) · [API Reference](docs/api-reference.md) · [Runtime Architecture](docs/runtime-internals.md)
- [Benchmarks](docs/benchmarks.md) · [Compatibility FAQ](docs/compatibility.md) · [Playground & Onboarding](docs/playground.md) · [Operations & Evidence](docs/operations.md)
- Earlier rounds: [V5 Final Report](docs/reports/v5-final-report.md) · [V4 Final Report](docs/reports/v4-final-report.md) · [V3 Final Report](docs/reports/v3-final-report.md)

## 12. Contributing & License

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --no-fail-fast
```

Dual-licensed under [MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE). External datasets retain their upstream licenses documented under [data/datasets/manifests/](data/datasets/manifests/).
