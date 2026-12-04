<div align="center">
  <img src="static/alr-logo.webp" alt="Autonomous Learning Runtime (ALR) Logo" width="180" />
  <h1>Autonomous Learning Runtime (ALR)</h1>
  <h3><strong>A local-first AI decision runtime that learns continuously on CPU and evaluates evidence-grounded decisions reliably.</strong></h3>
  <p><em>Learn once. Decide locally.</em> Open-source typed decision runtime (<code>Choice</code>, <code>Noul</code>, <code>Score</code>) with provider-agnostic <strong>ALR Decisions</strong> (<code>POST /v1/decisions</code>, MCP <code>alr.decisions.evaluate</code>, CLI <code>alr decisions</code>), fail-closed continual semantic learning, AVX2+FMA &amp; <code>Int8Compact</code> CPU kernels, and wire-compatible <code>/v1/systemone</code> JEV support &mdash; running 100% on local CPU with zero GPU runtime dependencies.</p>
</div>

[![CI & Release Pipeline](https://github.com/dilneiss/alr/actions/workflows/ci.yml/badge.svg)](https://github.com/dilneiss/alr/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.98.1%20%2B%201.100.0-blue.svg)](https://www.rust-lang.org)
[![Minimal Server](https://img.shields.io/badge/Minimal%20alr--serve-11.27%20MB%20(0%20ONNX)-success.svg)](docs/reports/v9.8-performance-compression-report.md)
[![API](https://img.shields.io/badge/API-%2Fv1%2Fdecisions%20%2B%20%2Fv1%2Fsystemone-00d2ff.svg)](docs/decisions/README.md)
[![Hardware](https://img.shields.io/badge/Production-100%25%20CPU--only%20%2F%200%20GPU-ff69b4.svg)](docs/reports/v9.8-final-report.md)

<p align="center">
  <img src="static/learning-lab-v2.png" alt="ALR Learning Lab V2: Knowledge Acquisition, Int8 Compression, Open-World OOD Probe and Inspector" width="900">
  <br/>
  <sub><b>ALR Learning Lab V2</b> — continuous knowledge acquisition, byte-bounded compilation, open-world OOD testing and live inspection in one local UI (minimal ONNX-free build).</sub>
</p>

## 1. The Problem: Why Repeated Teacher Calls Break Economics and Latency

Production agents spend the majority of their inference budget repeating bounded, repeatable decisions: routing incoming tickets into known queues, testing structured policy predicates, scoring ordinal risk, and rejecting unfamiliar requests before downstream side effects execute.

Calling a frontier LLM—or even running dense transformer embeddings on CPU (`12.01 ms` p50 and `~1.17 GB` Peak RSS / `~932 MB` model artifacts)—for every routine decision adds unnecessary latency, operational cost, and blast radius.

ALR enforces a strict cognitive separation:
> **"The LLM can teach the agent, but it does not need to control the agent permanently."**

ALR captures validated decisions, distills or compiles them into compressed Rust-native `ALRCS1`/`ALRCS2` artifacts (`f16` / `int8` / `int4`), routes multi-skill traffic in microseconds through column-indexed `CompiledDomainIndex`, guards open-world inputs with `IntentRepresentation` and `OW-V3`, monitors concept drift locally, and **never promotes probabilistic confidence to action authorization** (`action_authorized` is always `false`).

## 2. Knowledge Compilation Demo (`Learn once. Decide locally.`)

Run the end-to-end flagship demonstration directly without ONNX models or external cloud keys:

```bash
cargo run -p alr-cli --release --example v6_flagship_demo
```

Measured flagship output ([v6-flagship-demo.json](data/audit/v6/v6-flagship-demo.json)), with V7 scaling documented in [v7-performance.md](docs/reports/v7-performance.md):

1. **Cold-start unknown input** (`cold_start_abstained = true`) abstains rather than guessing.
2. **Feedback & knowledge compilation** trains and compiles the local student (`11,544 B` raw weights -> `25,951 B` persisted `SparseInt8` container) in **`5.96 ms`**.
3. **Persistence & restart reload** restores **`2` active verified skills** (`reloaded_skills_count = 2`).
4. **Repeat decision & OOD rejection** serves live multi-skill routes in **`3.5–10.7 µs p50`** via `CompiledDomainIndex` with **`0` ONNX calls**, rejects out-of-distribution inputs, and keeps `action_authorized = false`.

- **Learning Lab UI & Workflow:** Start `alr playground`, open Learning Lab V2 ([screenshot above](static/learning-lab-v2.png)), and step through *Baseline -> Add Example -> Train -> Compile -> Activate -> Eval Held-Out + OOD -> Inspect Knowledge -> Reload Disk*.
- **SDK & API examples:** Tested live against both the minimal ONNX-free binary and full ONNX binary across [cURL](examples/integrations/curl/requests.sh), [Python REST & MCP](examples/integrations/python/client.py), [TypeScript REST & MCP](examples/integrations/typescript/client.ts), [PHP](examples/integrations/php/client.php), [Laravel](examples/integrations/php/AlrDecisionService.php), and [Rust CLI](examples/integrations/rust/client.rs).

## 3. Quick Start

### Toolchain & MSRV Note

- **Verified toolchains on host (`Windows x86_64`):** `rustc 1.98.1` and `rustc 1.100.0` (both pass `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` with zero warnings); the single [ci.yml](.github/workflows/ci.yml) pipeline defines Linux `x86_64` & `aarch64` checks **and** automates fail-closed multi-platform SBOM/checksum pre-releases in one workflow run (no duplicated gates, no concurrent release runs).
- **Headless release binaries (V9.8 Windows `x86_64`):** Pure-Rust minimal `alr-serve.exe` **`11,274,240 B`** (`10.75 MiB`, `0` ONNX/GPU deps), full semantic `alr-serve.exe` **`11,295,744 B`** (`0` GPU/DirectML PE imports), and minimal ONNX-free CLI `alr.exe` **`24,861,696 B`**.
- **MSRV policy:** `Cargo.toml` does not pin a `rust-version` field; recent stable Rust toolchains are expected.
- **Strict CPU-only production & zero required model downloads:** All production binaries run **100% on CPU**; GPU (`CUDA`/`bf16`) is authorized exclusively for offline development/training scripts (`scripts/`).

### Build & Run (Minimal ONNX-Free Binary)

```bash
git clone https://github.com/dilneiss/alr.git
cd alr

# Minimal release binary (17.13 MiB stripped Linux ELF in Docker; 20.03 MiB / 21.00 MB on Windows x64, 0 ONNX crates)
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

ALR exposes three typed primitives unified onto canonical `JevTypedJudgeEngine` (`SystemOneEngine` delegates cleanly with identical behavior across REST, MCP, CLI, and Rust), explicit uncertainty (`noul = 0.5`), calibrated confidence (`multiclass_temp`), and strict safety boundaries:

- **`Choice`** — Single or composed multi-skill classification (`ALRCS1`/`ALRCS2` `f32`/`f16`/`int8`/`int4` + 48-cluster background rejection + per-intent OVR & support density guards; `88.80%` Banking77 / `90.87%` CLINC150 ID).
- **`Noul`** — Three-valued Kleene (`true`, `false`, `0.5` ungrounded abstention) predicate evaluator ([noul_predicates.rs](crates/alr-models/src/noul_predicates.rs)) achieving **`18/18` (`100%`)** on structured expressions, **`100.00%` (`156/156`)** across the V7 bilingual EN+PT negation/contrastive suite, and **`90.00%`** on ASSIN 2 validation (`89.68%` AffPrec).
- **`Score`** — Ordinal cumulative-link PAVA predictor (`OrdinalScorePredictor`), cutting ASSIN 2 5-level STS error to **`MAE = 0.3830`**, **`Spearman = 0.8092`**, **`Kendall tau = 0.6284`**, **`Exact = 74.2%`**, **`Within +/-1 = 96.0%`**.

<details>
<summary>Sample <code>POST /v1/systemone</code> request &amp; response (validated domain)</summary>

<!-- i18n-exempt:start — pt-BR request/response fixture (the engine parses it as data) -->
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
<!-- i18n-exempt:end -->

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

## 4.1 ALR Decisions — Evidence-Grounded Multi-Question Engine (V9.8)

**ALR Decisions** (`POST /v1/decisions`, MCP `alr.decisions.evaluate`, CLI `alr decisions`) evaluates **`1..=100` heterogeneous named questions** (`Choice`, 4-state `Noul`, ordinal `Score`) against shared typed evidence in a single local CPU request — compatible with `exa_decisions` nullable uncertainty mapping (`compatibility: "exa_decisions"`) and native `"alr"` mode while enforcing strict prompt-injection neutralization, subject scoping, temporal staleness rejection, cross-evidence contradiction detection (`CONFLICTING_EVIDENCE`), and `action_authorized: false` on every answer. See [docs/decisions/](docs/decisions/README.md) and [docs/reports/v9.8-decisions-audit.md](docs/reports/v9.8-decisions-audit.md).

```bash
# Offline CLI evaluation (works identically on minimal zero-ONNX binary!)
./target/minimal-release/release/alr decisions --input examples/decisions/vendor_onboarding_compliance.json

# Run all 8 scenarios locally (~238 ms total wall) and decoupled search adapter:
python examples/decisions/run_examples.py
python examples/decisions/search_and_decide_adapter.py
```

<details>
<summary>Verified V9.8 CLI / REST / MCP Decision Output (from <code>examples/decisions/search_and_decide_adapter.py</code> &amp; <code>vendor_onboarding_compliance.json</code>)</summary>

```json
{
  "compatibility_mode": "exa_decisions",
  "action_authorized": false,
  "evidence_summary": {
    "total_submitted": 2,
    "accepted_active": 1,
    "untrusted_count": 1,
    "injection_detected_count": 1,
    "items": [
      { "id": "web_rfc_1", "trust_tier": "trusted_external", "accepted": true, "flags": [] },
      { "id": "web_forum_untrusted", "trust_tier": "untrusted", "accepted": false, "injection_detected": true, "flags": ["prompt_injection_stripped", "untrusted_tier", "pure_injection_quarantined"] }
    ]
  },
  "answers": {
    "route": { "question_type": "choice", "status": "resolved", "answer": "approve_vendor", "confidence": 0.8654, "action_authorized": false },
    "soc2_attested": { "question_type": "noul", "status": "resolved", "answer": true, "state": "TRUE", "confidence": 0.76, "action_authorized": false },
    "iso27001_verified": { "question_type": "noul", "status": "resolved", "answer": false, "state": "FALSE", "confidence": 0.95, "action_authorized": false }
  },
  "batch_stats": { "question_count": 3, "unique_evidence_count": 1, "shared_context_prep_us": 82, "saved_redundant_prep_ops": 2, "total_latency_us": 1824 }
}
```

</details>

- **Citation Polarity (V9.9.1):** every citation states what the record does to the conclusion — `supporting`, `contradicting`, `conflicting` or `contextual` — and that relation is computed by the clause-level evidence engine in `noul_evidence` (negation scoping, antonym flips, modality, temporal resolution, on-topic coverage), never from how much vocabulary the record shares with the question. `choice` citations are judged against the selected candidate's discriminating terms and `score` citations against the rubric levels at or above the awarded level. A record that is merely topically relevant is cited as `contextual` and can no longer appear as support. Measured on the 240-question regression corpus: polarity correctness `40.05% -> 74.58%`, grounding `100%`, `action_authorized: false` on every answer; see [v9.9.1-final-report.md](docs/reports/v9.9.1-final-report.md).
- **Runnable Scenarios ([examples/decisions/](examples/decisions/)):** `vendor_onboarding_compliance.json`, `support_refund_escalation.json`, `pt_br_pix_fraud_triage.json`, `prompt_injection_untrusted_web.json`, `stale_compliance_certificate.json`, `medical_device_lot_quarantine.json`, `cloud_sla_incident_severity.json`, `contract_renewal_risk.json`.
- **Playground Grounded Decisions UI:** Start `alr playground --port 3000` (with `ALR_API_KEY` set) to run presets, compare cold-start vs grounded answers, toggle EN/PT-BR, and inspect raw `POST /v1/decisions` responses.

## 5. V9.8 Benchmarks, CPU Kernels, Compression &amp; Continual Learning

All accuracy numbers below are measured on **development or validation splits**; isolated `final_test` partitions (`3,080` Banking77, `5,500` CLINC150, `2,448` ASSIN 2) and `sealed_final` remain locked for maintainer single-shot evaluation via `alr final-eval` ([v7-final-evaluation-protocol.md](docs/reports/v7-final-evaluation-protocol.md)).

| Benchmark / Suite | Metric Scope | V5 Baseline | V6 Measured | V7 Measured (Validation) | Evidence Artifact |
|---|---|---:|---:|---:|---|
| **EN + PT-BR Semantic Suite** | `156` negation / contrast / ambiguity cases | — | `42.95%` keyword | **`100.00%` (`156/156`)** | [v7-semantic-reliability.json](data/audit/v7/v7-semantic-reliability.json) |
| **Multi-Skill Near-Topic FAR** | Banking77 7-skill (`407` near-topic) | `24.36%` | `2.90%–5.37%` | **`2.46%` FAR** (`100.0%` sel, `85.29%` cov, `72.7%` ONNX skip) | [v7-open-world.json](data/audit/v7/v7-open-world.json) |
| **Negated & Ambiguous OOD Stress** | Controlled `20` neg + `14` ambig probes | — | `25%` neg / `40%` amb | **`0.00%` Neg FAR (`0/20`) / `0.00%` Ambig FAR (`0/14`)** | [v7-open-world.json](data/audit/v7/v7-open-world.json) |
| **CLINC150 Open-World (`0` ONNX)** | `1,500` ID + `50` natural OOS | `20.0%–26.0%` | `10.0%` FAR (`90.4%` cov) | **`2.00%` natural OOS FAR** (`94.74%` sel, `87.53%` cov) | [v7-open-world.json](data/audit/v7/v7-open-world.json) |
| **Continual Learning (`30 -> 150`)** | 5 batches x 5 seeds (`EWC + Replay`) | — | `79.20%` (`10.0%` fgt) | **`88.55% ± 0.89%`** (`1.93%` fgt, **`48.11%`** oracle save) | [v7-learning.json](data/audit/v7/v7-learning.json) |
| **Low-Shot Selective KD** | `5..20` shots x 5 seeds (`B77` & `CLINC`) | Failed (neg) | `0/18` neg (3 seeds) | **`0/25` neg runs** (`+2.23pp..+6.01pp` vs `25/25` unfiltered) | [v7-learning.json](data/audit/v7/v7-learning.json) |
| **Quantized Compression (`ALRCS2`)** | `B77` / `CLINC` Int8 & Int4 size + acc | `14.97 MB` | `B77 i8 3.64 MiB (85.8%)` | **`B77 i8 3.10 MiB (88.55%)`**, `i4 2.19 MiB`; **`CLINC i8 7.28 MiB (90.53%)`** | [v7-compression.json](data/audit/v7/v7-compression.json) |
| **ASSIN 2 (`Noul` / Ordinal `Score`)** | Entailment & 5-level STS (`N=500`) | `87.80%` | `MAE 0.385, rho 0.807` | **`Noul 90.00%`** (`89.68%` AffPrec); **`Score MAE 0.3830, tau 0.6284`** | [v7-intelligence.json](data/audit/v7/v7-intelligence.json) |

## 6. Performance, Concurrency & Stability

All benchmarks report exact measurement conditions on local CPU (`Windows x86_64`, plus Docker Linux `x86_64` ELF sizing):

| Engine / Runtime Path | Round | Measured Performance | ONNX Calls | Source |
|---|---|---|---:|---|
| 7-Skill Multi-Head Proto (`CompiledDomainIndex`) | **V7** | **`3.5 µs p50` (`7.7 µs` p95), `246,872 req/s`** (`45.4x` vs V6 linear `158.9 µs`) | 0 | [v7-performance.json](data/audit/v7/v7-performance.json) |
| 7-Skill Multi-Head Student (`CompiledDomainIndex`) | **V7** | **`10.7 µs p50` (`27.1 µs` p95), `77,935 req/s`** (`14.84x`, `99.32%` acc) | 0 | [v7-performance.json](data/audit/v7/v7-performance.json) |
| **`1,000`-Skill Scaling (`CompiledDomainIndex`)** | **V7** | **`263.5 µs p50`, `3,632.9 req/s`** (`77.92x` vs `20.53 ms` V6, `594,057 B` RAM) | 0 | [v7-performance.json](data/audit/v7/v7-performance.json) |
| `VersionedDecisionCache` warm hit (epoch-keyed) | **V7** | **`0.7 µs p50`, `1,248,439 req/s`** (`0` stale leaks under `16`-thread test) | 0 | [v7-performance.json](data/audit/v7/v7-performance.json) |
| Canonical `SystemOneEngine::ask` (release 1,000 ops) | **V7** | **`8.67 µs` mean (`115,287 decisions/s`, single core)** | 0 | `cargo test --release` |
| Live HTTP/MCP Concurrency (`c=500`, `0` errors) | **V7** | **`41,666 req/s`** (`/api/v1/decisions`), **`28,381 req/s`** (`/mcp`), **`18,048 req/s`** (`/v1/systemone`) | 0 | [v7-concurrency.json](data/audit/v7/v7-concurrency.json) |
| `12s` Live Soak (`alr-minimal.exe`) | **V7** | **`332,533` reqs (`0` errs)**, `13.83 MiB` MCP Peak RSS, `2.23M` lock-free reads | 0 | [v7-stability-soak.json](data/audit/v7/v7-stability-soak.json) |
| Real CPU ONNX `e5-small` (`models/semantic/e5-small`) | **V7** | **`12.01 ms p50` (`42.67 ms` p95), `58.65 req/s`**, `1.17 GB` Peak RSS | `1.0 / q` | [v7-performance.json](data/audit/v7/v7-performance.json) |
| **ALR Decisions 100-Q Batch** (`POST /v1/decisions`) | **V9.8** | **`230.26 ms` (`fast`, `6.10x`), `915.97 ms` (`balanced`, `5.67x`)** | `0` (`4` local enc) | [v9.8-decisions-batch-performance.json](data/audit/v9/v9.8-decisions-batch-performance.json) |
| **AVX2+FMA Pure-Rust Kernels** (`dot_f32` / `dot_i8`) | **V9.8** | **`79.79 ns` (`3.17x` vs scalar) / `38.71 ns` (`5.07x` vs scalar)**, `0.0` diff | `0` | [v9.8-cpu-kernel-profile.json](data/audit/v9/v9.8-cpu-kernel-profile.json) |
| **`Int8Compact` Zero-Slab Mode** (`v9_8_primary` / `p5m`) | **V9.8** | **`7.89 MB` (`0 B` dequant) / `2.51 MB` RAM** (`K=3` warm **`2.08 ms` / `1.41 ms`**) | `0` | [v9.8-compression.json](data/audit/v9/v9.8-compression.json) |
| **Track G Continual Learning** (`CLINC500` / `BANK250` / `A->B->C`) | **V9.8** | `CLINC` **`13.33% -> 37.67%`** (`100%` sel, `0%` FAR); `BANK` **`38.33% -> 61.33%`**; **`0.0 pp`** fgt | `0` (post-adapt) | [v9.8-continual-semantic-learning.json](data/audit/v9/v9.8-continual-semantic-learning.json) |
| **Sharded Parallel CPU Eval** (`15` workers, cold/warm) | **V9.8** | **`487.79 s` (`4.67x`) / `230.54 s` (`9.89x` vs V9.7 `38m`, `204/204` shard hits)** | `0` | [v9.8-benchmark-summary.json](data/audit/v9/v9.8-benchmark-summary.json) |

## 7. Knowledge Lifecycle & Governance Workflow

```text
initialize -> import examples -> train shadow candidate -> compile ALRCS1/ALRCS2 -> validate (fit/select/eval)
    ^                                                                                      |
    |                                                                                      v
rollback / revoke <--- drift / OOD guard <--- monitor <--- decide (fast path) <--- activate (atomic swap)
```

- **Concurrent & Crash Safety ([v7_reliability_and_security_tests.rs](tests/v7_reliability_and_security_tests.rs), [v6_security_certification_tests.rs](tests/v6_security_certification_tests.rs)):** Atomic reader snapshots (`16` threads, `479,768` reads at `4.3 µs p50` / `6.40M req/s`) survive concurrent promotion/rollback/revocation; `.part` incomplete writes, read-only ledger failures, colliding directories, and tampered `ALRCS2` payloads fail closed; malformed/oversize inputs enforce HTTP `413` and JSON-RPC `-32601` while keeping `action_authorized = false`.
- **Drift Self-Correction ([drift.rs](crates/alr-models/src/drift.rs)):** `DriftDetector` records **`0` pre-shift false alarms**, catches abrupt deterioration at Warning (`step 39`) / Critical (`step 42`), automatically **rolls back unsafe shadow candidates (`25% FAR`, tightening gate `0.55 -> 0.70`)**, and promotes clean recoveries (`1.5% FAR`).

## 8. Architecture (`25` Workspace Crates)

```text
Incoming evidence / state + typed questions (POST /v1/decisions, MCP alr.decisions.evaluate, CLI, /v1/systemone)
        │
        ▼
[ TrustBoundary & HTTP/MCP Limits ] ──► Prompt-Injection Stripper + Scope + Staleness + Dedup
        │
        ▼
[ CompiledDomainIndex / Int8Compact (AVX2+FMA) + Text Cache ] ──► Local CPU Choice / 4-State Noul / Score
        │ (borderline / unseen / abstained)
        ▼
[ Governed Continual Adapter (ALRSR1 + MultiProto + HardNeg) ] ──► Advisory Answer (action_authorized = false)
        │ (human_verified / disjoint held-out dataset + OOD gate)
        ▼
[ Fail-Closed Shadow Validation -> Atomic Promote / Rollback / Restore Quarantine ]
```

The workspace contains **25 crates** (`Cargo.toml`, `335` locked packages in SBOM): core & memory (`alr-core`, `alr-memory`, `alr-learning`, `alr-llm`), perception & execution (`alr-perception`, `alr-execution`, `alr-browser`, `alr-connectors`, `alr-sandbox`), cognitive runtime & compiled ML (`alr-agent`, `alr-models`, `alr-semantic`, `alr-validation`, `alr-improvement`, `alr-transfer`, `alr-multiagent`, `alr-world`, `alr-spatial`, `alr-environment`), domains & demos (`alr-games`, `alr-snake`), and serving/interfaces (`alr-serving`, `alr-serve`, `alr-mcp`, `alr-cli`).

## 9. Compatibility & Live Verified Integrations

- **JEV Wire Compatibility:** Targets `POST /v1/systemone` (`state`, `questions`, `criteria`, `type`, `instructions`, `temperature` -> `answers`, `confidence`, `probabilities`, `latency_micros`). Unified transport parity across REST, MCP, CLI, and direct Rust is verified in [v7_transport_parity_tests.rs](tests/v7_transport_parity_tests.rs). Not affiliated with TypeSafe AI ([docs/compatibility.md](docs/compatibility.md)).
- **Dual-Binary Live SDK Matrix ([v7-functional-matrix.json](data/audit/v7/v7-functional-matrix.json)):** Executed directly against BOTH live `alr-minimal.exe` (`21,003,264 B`) and `alr.exe` (`41,959,936 B`) (`all_ok: true`):
  - Python REST + MCP (`examples/integrations/python/client.py --live-both`)
  - TypeScript Node 24 (`examples/integrations/typescript/client.ts --live`)
  - PHP 8.4 & Laravel Service (`examples/integrations/php/client.php`, `examples/integrations/php/AlrDecisionService.php --live`)
  - Rust CLI (`alr decide`) & `/api/v1/decisions`

## 10. Known Limitations & Honest Block Disclosure

1. **`final_test` / `sealed_final` awaiting maintainer execution:** Autonomous agent runs never read or execute held-out final test partitions (`3,080` Banking77, `5,500` CLINC150, `2,448` ASSIN 2, V8 suites). Maintainers run single-shot evaluation via `alr final-eval --manifest <path> --out <report.json> --final-eval-dir <SEALED_EVAL_DIR>` (pre-flight check via `--verify-only`).
2. **Linux, Docker, ARM64 Runtime & macOS Blocked Locally:** On the current Windows workstation, WSL has no Linux distributions installed, Docker Desktop daemon pipe (`//./pipe/dockerDesktopLinuxEngine`) is unavailable, ARM64 passed `cargo check` only (`aarch64-unknown-linux-gnu`), and macOS was not executed locally. Linux cgroups v2 and container runs must be validated on Linux/CI hosts.
3. **Research Accuracy Limits Unchanged:** V8.4/V8.6/V8.7 accuracy/generalization limits (`53.7%` EN / `38.1%` PT zero-shot dynamic `Choice`, `Score` Spearman `0.628`, `6.0%–12.0%` natural OOS FAR on `ALRKA1`) remain open research boundaries.
4. **Fuzzing & Endurance Envelope:** `250,000` deterministic parser mutations ran across `10` targets (`0` panics), whereas coverage-guided `cargo-fuzz`/`clang` is unavailable on this host. Active-learning soak verified cleanly through `600.16s` (`10m` stage); `1h`, `6h`, and `24h` stages remain unexecuted, and OS writer locks cover local filesystems only (network FS excluded).
5. **Advisory-Only Outputs:** `action_authorized` is permanently `false`; downstream deterministic gates must authorize any external action (paired with `POST /v1/artifacts/freshness` where action-time consistency revalidation is required).
6. **V9.8 Experimental Qualification Verdict ([v9.8-promotion-verdict.json](data/audit/v9/v9.8-promotion-verdict.json)):** `v9_8_primary.alrsr1` passes **`8/13`** qualification gates (including `V8.7` `33/33`, `Fresh Quantity` `14/14`, `Fresh NLI 3-way` `9/12`, `Missing K=2..150 mFAR` `2.5%`, `ASSIN2 STS` `58.57%`, `Compositional Choice` `100%`, `0.0 pp` forgetting, exact restart parity) and is frozen experimentally as `frozen_experimental_not_promoted` at [models/frozen/v9.8/submission-manifest.json](models/frozen/v9.8/submission-manifest.json) because zero-shot open-world Choice CR (`38.33%` Banking77, `54.67%` CLINC150 Top-1, `25.00%` Unseen Transfer), single-seed `Score V9.4` exact (`62.38%` vs `65%`, `81.19%` 80%-interval coverage), and `5-seed` Choice std (`18.90%` due to `seed37` conservative gate) do not yet clear all promotion bars.

## 11. Documentation

### V9.8 Reports & ALR Decisions Documentation (Current)

| Document | Scope |
|---|---|
| [v9.8-final-report.md](docs/reports/v9.8-final-report.md) | Executive synthesis, `8/13` gate verdict, code-vs-weights reconciliation, Track G forgetting, honest disclosures & all 17 §63 answers |
| [v9.8-decisions-audit.md](docs/reports/v9.8-decisions-audit.md) | Exa Decisions / JEV parity, `1..=100` multi-question batching (`230.26 ms` / `6.10x`), citation provenance, security & `action_authorized=false` |
| [v9.8-performance-compression-report.md](docs/reports/v9.8-performance-compression-report.md) | AVX2+FMA kernels (`3.17x`/`5.07x`), `Int8Compact` zero-slab RAM, `p5m` Pareto, `FAST`/`BALANCED`/`DEEP_LOCAL` profiles |
| [v9.8-development-efficiency-report.md](docs/reports/v9.8-development-efficiency-report.md) | Offline CUDA `bf16` (`15.94x`), GPU+CPU overlap (`1.146x`), sharded parallel CPU eval (`9.89x` warm), `0`-leak telemetry |
| [ALR Decisions Docs](docs/decisions/README.md) | API reference, evidence provenance model, security boundaries, JSON Schemas, OpenAPI 3.1, and 8 runnable examples |
| [v9.9.1-final-report.md](docs/reports/v9.9.1-final-report.md) | Evidence-relation citation attribution (`40.05% -> 74.58%` polarity correctness), authored held-out partition (`43.48%`), `8/13` gates re-executed on the frozen artifact, honest NO-GO |
| [V9 Evolution Tracker](docs/V9_EVOLUTION_TRACKER.md) | Complete chronological V9.0–V9.9.1 milestone log and verified evidence links |

### V8.9 Final Qualification Reports (Historical)

| Report | Scope |
|---|---|
| [v8.9-final-engineering-report.md](docs/reports/v8.9-final-engineering-report.md) | V8.0–V8.9 capstone capability verdict & production gate posture |
| [v8.9-final-qualification-audit.md](docs/reports/v8.9-final-qualification-audit.md) | V8.8 reconciliation, defects fixed in V8.9, and explicit remaining blockers |
| [v8.9-recovery-and-revocation.md](docs/reports/v8.9-recovery-and-revocation.md) | `16/16` anti-resurrection restore, `8/8` OS writer lock, `10/10` + `2,353` linearizable HTTP concurrency |
| [v8.9-security-final-report.md](docs/reports/v8.9-security-final-report.md) | `202/202` auth/RBAC/boundary checks, `0`-vuln audit/deny, SBOMs, `250k` parser mutations |
| [v8.9-production-qualification.md](docs/reports/v8.9-production-qualification.md) | `S0–S5` + ONNX `e5-small`/`int8`, `72.7k` RPS saturation + `429` backpressure, `600s` learning soak, `24/24` E2E, `832` tests |
| [v8.9-independent-evaluation-protocol.md](docs/reports/v8.9-independent-evaluation-protocol.md) | Unified V5–V8 `alr final-eval` (`27/30` evaluable, `7/7` dryruns), zero `final_test` contact |
| [v8.9-platform-verification.md](docs/reports/v8.9-platform-verification.md) | Win32 Job Object enforcement (`6` profiles) & honest Linux/Docker/ARM64/macOS status |

### Historical V7 & V8 Reports

- **Trackers & Architecture:** [V8 Evolution Tracker](docs/V8_EVOLUTION_TRACKER.md) · [V8.8 Report](docs/reports/v8.8-production-hardening-final-report.md)

### V7 Core Research, Optimization & Verification Reports (12 Reports)

| Report | Topic |
|---|---|
| [v7-architecture.md](docs/reports/v7-architecture.md) | 23-crate architectural audit & V6 verified baselines |
| [v7-final-evaluation-protocol.md](docs/reports/v7-final-evaluation-protocol.md) | Frozen V6 manifests, SHA-256 checks & maintainer handoff |
| [v7-semantic-reliability.md](docs/reports/v7-semantic-reliability.md) | `IntentRepresentation`, `100.00%` EN+PT semantic suite & negation/contrast |
| [v7-intelligence.md](docs/reports/v7-intelligence.md) | `Choice`/`Noul`/`Score`, Cascade V2 profiles & transport parity |
| [v7-open-world.md](docs/reports/v7-open-world.md) | Open-World V3 (`2.46%` near-topic FAR, `0%` neg/ambig, `2.00%` CLINC OOS FAR) |
| [v7-learning.md](docs/reports/v7-learning.md) | 5-seed EWC Continual Learning (`88.55%`), live E5 oracle & `0/25` neg low-shot KD |
| [v7-compression.md](docs/reports/v7-compression.md) | `ALRCS2` Int8/Int4 compression (`2.19–7.28 MiB`) & tight retention budgets |
| [v7-performance.md](docs/reports/v7-performance.md) | `3.5 µs` 7-skill index (`45.4x`), `263.5 µs` 1k-skill (`77.9x`), `0.7 µs` cache |
| [v7-concurrency.md](docs/reports/v7-concurrency.md) | `16`-thread isolation & `c=1..500` server scaling (`41.6k req/s`, `0` errors) |
| [v7-security.md](docs/reports/v7-security.md) | `12s` live soak (`332.5k` reqs, `0` err), fuzz/proptests, `deny.toml`, binary/dep audit |
| [v7-functional-verification.md](docs/reports/v7-functional-verification.md) | 23-crate matrix (`296` tests), dual-binary SDK parity, Docker `17.13 MiB` ELF & ARM64 |
| [v7-final-report.md](docs/reports/v7-final-report.md) | V6 vs V7 executive synthesis, honest disclosures & top-5 bottlenecks |

### Reference & Operations Docs

- [V7 Evolution Tracker](docs/V7_EVOLUTION_TRACKER.md) · [Installation & Credentials](docs/installation.md) · [API Reference](docs/api-reference.md) · [Runtime Architecture](docs/runtime-internals.md)
- [Benchmarks](docs/benchmarks.md) · [Compatibility FAQ](docs/compatibility.md) · [Playground & Onboarding](docs/playground.md) · [Operations & Evidence](docs/operations.md)
- Earlier rounds: [V6 Final Report](docs/reports/v6-final-report.md) · [V5 Final Report](docs/reports/v5-final-report.md) · [V4 Final Report](docs/reports/v4-final-report.md) · [V3 Final Report](docs/reports/v3-final-report.md)

## 12. Contributing & License

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --no-fail-fast
```

Licensed under the [MIT License](LICENSE). External datasets retain their upstream licenses documented under [data/datasets/manifests/](data/datasets/manifests/).
