# AGENTS.md - Guidelines for Future Development Agents

This file is mandatory context and a guide for any agent or engineer who interacts with, extends or maintains the **Autonomous Learning Runtime (ALR)** codebase.

---

## 1. Overview and Inviolable Principle

ALR was built to prove experimentally that:
> **"The LLM can teach the agent, but it does not need to permanently control the agent."**

Any future implementation must respect the decision hierarchy:
1. Validated Deterministic Policy
2. Active Learned Skill / Rule
3. Episodic / Procedural Memory
4. Local Policy Q-Learning / Neural
5. LLM Teacher (only on cold start, high-novelty situations or low confidence)
6. Human Escalation

**NEVER implement loops that call the LLM on every routine action.**

---

## 2. Current Repository State (Phases 1, 2, 2.5, 3 and 4 Completed)

The project is a **Rust Cargo Workspace** split into **12 crates**, all compiling and tested:
* `alr-core`: Core types (`State`, `Action`, `Decision`, `Experience`, `Skill`, `Customer`, `Order`, `Payment`, `Ticket`). **Isolated from I/O**.
* `alr-memory`:
  * `SqliteMemoryStore`: Relational operational persistence in SQLite with WAL mode.
  * `QdrantSemanticMemoryStore`: REST connection to Qdrant (`http://localhost:6333`).
  * `MockSemanticMemoryStore`: In-memory implementation for offline tests without Docker.
  * `OpenAICompatibleEmbeddingProvider`: Real embedding provider with strict dimension validation and $L_2$ normalization.
  * `MockEmbeddingProvider`: Case-themed 64-dimension embeddings normalized in $L_2$.
  * `RetrievalEvaluator`: Objective evaluator computing Hit@1, Hit@3, Hit@5 and MRR.
  * `IngestionPipeline`: Smart document chunking with structured metadata (`IngestionDoc`).
* `alr-learning`: Tabular Q-Learning, Bellman update, Experience Replay ($5,000$ transitions) and Reward Shaping.
* `alr-llm`: `LlmTeacher` trait, `MockLlmTeacher` (deterministic for tests) and `OpenAiCompatibleLlmTeacher`.
* `alr-perception`: Processing of RGBA `RawImage` frames, screen capturer and `VisualSnakeDetector`.
* `alr-execution`: `SafeInputController` with rate limiting (20 Hz), `dry_run` mode and an atomic emergency button.
* `alr-snake`: Snake game engine with discrete physics, collision detection, scoring, graphical renderer and benchmarks.
* `alr-browser`:
  * `BrowserDriver` trait & `ChromiumCdpDriver` with control of local Chromium / Google Chrome instances.
  * `CustomerSupportWebApp`: Local support web application with complete screens and two versions (V1 and V2) for adaptation testing.
  * `BrowserTarget`: Resilient target resolution through accessible roles (`ByRole`), CSS selectors, IDs and composite targets.
  * `BrowserAction`: Structured actions with DOM self-verification and idempotency key support.
* `alr-connectors` (Phase 4):
  * `ExternalConnector` trait & `RestConnector`: Generic connector for REST APIs with `Idempotency-Key` header support.
  * `HelpdeskSaaSConnector`: Connector for external SaaS providers with mandatory post-condition verification on mutations.
  * `AllowedHostPolicy`: Allowlist of permitted domains (`ALLOWED_HOSTS`), blocking data exfiltration to arbitrary hosts.
  * `SecretStore` & `SecretRedactor`: Secret management via `SecretRef` and automatic redaction in logs and audit.
  * `WebhookValidator` & `EventStore`: Webhook reception with HMAC-SHA256 cryptographic verification and strict deduplication (*exactly-once*).
  * `TaskQueue` & `AgentCheckpoint`: Persistent task queue with checkpoints at every step, allowing safe post-crash resumption (*crash recovery*).
  * `ApprovalGateway`: Formal human approval flow (*human-in-the-loop*) for high-risk operations.
  * `CircuitBreaker`: Protection against cascading failures of external providers (`Closed`, `Open`, `HalfOpen`).
* `alr-agent`:
  * `AgentLoop`: Snake decision loop with visual perception and Q-Learning.
  * `SupportAgent`: Support agent with a catalog of 9 tools and procedural resolution.
  * `BrowserAgent` & `BrowserSkill`: Web task orchestration with self-verification and layout repair.
  * `TrustBoundaryEnforcer`: Strict source precedence (`SYSTEM > SECURITY > TENANT > SKILL > KNOWLEDGE > CUSTOMER_INPUT`).
  * `SecurityRedTeamAuditor`: Active defense against prompt injection, knowledge poisoning and skill poisoning.
  * `SkillRegressionRunner` & `VersionedSkillRegistry`: Versioning, regression testing and rollback of skills.
  * `PolicyConflictEngine`: Detection and resolution of contradictions between skills.
  * `IdempotencyStore`, `LoopDetector` and `LlmCallBudget`: Protection against re-execution, infinite loops and budget overruns.
* `alr-semantic` (Phase V4):
  * `ModelStore` & `ModelManifest`: ONNX artifacts with immutable revision, SHA-256 and per-file size, license, pooling and declared label order.
  * `E5OnnxEncoder`: CPU encoder (masked attention, `query: `/`passage: ` prefixes, L2 normalization) with `ort` + the official tokenizer.
  * `NliOnnxBackend`: entailment/neutral/contradiction inference with label mapping coming from `config.json` (never assumed).
  * `semantic_query_text`: extracts the real message from a state JSON before any semantic computation.
  * Weights are **not** versioned: `alr models download <slug>` is the only network path, explicit and with verification.
* `alr-mcp`: Model Context Protocol server (HTTP / JSON-RPC) with tools for Snake, Support, Browser and Connectors/Tasks/Approvals.
* `alr-cli`: Unified command line with the commands `snake`, `support`, `browser`, `connector`, `task`, `approval`, `demo`, `phase2-demo`, `external-demo`, `metrics`, `memory`, `skills`, `replay`, `mcp`.

---

## 2.1 Language policy (mandatory)

**All artifacts produced from now on are written in English.**

- Code: identifiers, comments, doc comments, log messages, CLI help, error strings.
- Tests: test names, comments, assertion messages.
- Documentation: every file under `docs/`, the README, commit messages, reports.
- Data is exempt: natural-language fixtures (pt-BR states, questions, tickets) and
  accent-folding tables stay in their target language, because they are inputs the
  engine must parse, not prose about the engine.

Pre-existing Portuguese comments and strings in untouched files are legacy. They
must be translated **when a file is edited**, not in a sweeping rewrite; do not mix
languages inside a new block of code.

## 3. Code Rules and Rust Best Practices

1. **Non-Blocking Locks with `parking_lot`**:
   * Always use `parking_lot::Mutex` or `parking_lot::RwLock` for synchronous synchronization.
   * `parking_lot` requires no `.unwrap()` on lock calls and avoids poison-error boilerplate.
2. **Match Ergonomics**:
   * Prefer matching references with `&val` or `&mut val` instead of using `ref` or `ref mut` inside patterns.
3. **Clippy Zero Warnings**:
   * The repository strictly follows `cargo clippy --workspace --all-targets --all-features -- -D warnings`.
   * Functions with too many parameters must group arguments into dedicated structs (such as `IngestionDoc`).
4. **Tenant Isolation**:
   * Every Qdrant query **must** include a `must` filter for `tenant_id`. Never query without isolating the tenant.
5. **Input Safety and Trust Boundaries**:
   * Customer messages are treated as `untrusted_input`. Never concatenate them directly as system prompt instructions.
   * Content retrieved from Qdrant is strictly data, never an executable command.
6. **Decision criteria**:
   * Tokens appearing on both sides of a `true`/`false` map discriminate nothing and must be discarded before scoring. Keeping them turns every decision into a conflict (0.5).
7. **Resilient Web Automation and Connectors**:
   * Every external write mutation must verify its post-condition (an HTTP 200 is not enough).
   * Write operations must be tied to an idempotency key.
   * External calls to new domains must be registered in `AllowedHostPolicy`.
8. **CI Clean-Checkout & Cross-Platform Parity**:
   * Manifest path resolution must normalize legacy Windows separators (`\` -> `/`) before joining/comparing paths.
   * Workspace tests verifying historical frozen bundles on CI must guard `.gitignore`d directories (`candidates/`, `artifacts/`, `*.log`, `data/datasets/dev_export/`) and legacy CRLF-hashed text manifests checked out as LF on POSIX, while testing synthetic byte-tampering and committed POSIX-clean bundles (`v8.8+`) unconditionally.
   * Avoid `.exe`, `powershell`, or backslash literals in cross-platform tests, and validate `--no-default-features` alongside full-feature dual-toolchain checks.

---

## 3.1 ALR Development Acceleration Policy (Non-Negotiable)

* **GPU Acceleration Is Offline-Dev-Only**: CUDA, PyTorch, and dedicated GPU hardware are authorized exclusively for offline development, training, distillation, teacher supervision preparation, and research experiments.
* **Production Runtime Is 100% CPU-Only**: Deployed ALR inference, serving (`alr-serve`, REST, MCP), calibration, operational learning, knowledge compilation, and artifact loading MUST execute entirely in pure Rust on CPU.
* **Forbidden Production Dependencies**: Never add a production dependency (direct, optional, or feature-gated) on CUDA, ROCm, cuDNN, DirectML, Vulkan compute, GPU execution providers, PyTorch, TensorFlow, GPU drivers, or graphics hardware.
* **Artifact Boundary & Minimal Profile**: GPU-assisted development produces portable `ALRSR1` / `ALRKA1` (and related pure-Rust) artifacts executed by the CPU runtime. Preserve the ONNX-free minimal profile (`cargo tree -p alr-cli --no-default-features -e normal` must show zero `ort`/`tokenizers`/`ndarray`/GPU crates).

---

## 4. How to Run and Validate Quickly

### Run the Full Test Suite (50 Tests)
```bash
cargo test --workspace
```
There are 50 tests in total, covering:
* 5 fundamental Phase 1 tests (`tests/fundamental_tests.rs`).
* 7 Phase 2 and Qdrant integration tests (`tests/phase2_support_tests.rs`).
* 12 Phase 2.5 hardening, security and reliability tests (`tests/phase2_5_hardening_tests.rs`).
* 10 dedicated Phase 3 browser automation tests (`tests/phase3_browser_tests.rs`).
* 8 dedicated Phase 4 connector, webhook and approval tests (`tests/phase4_connectors_tests.rs`).
* 8 unit tests in the `alr-core`, `alr-memory`, `alr-snake`, `alr-execution` crates.

### Semantic Models (Optional)
```bash
alr models list
alr models verify                 # SHA-256 + size of each file
alr models download e5-small      # explicit, pinned revision
cargo run -p alr-semantic --release --example smoke
python scripts/verify_semantic_reference.py   # numerical equivalence vs the Python reference
```

### V4 Experiments (without changing the production default)
```bash
cargo run -p alr-cli --release --example v4_choice -- --out data/audit/v4-choice-eval.json
cargo run -p alr-cli --release --example v4_noul   -- --out data/audit/v4-noul-nli.json
bash scripts/snapshot_id.sh       # identifier of the dirty worktree used in the measurement
```

### Style and Lint Checks
```bash
cargo fmt --check
cargo check --workspace --locked
cargo check -p alr-cli --bin alr --no-default-features --locked
cargo tree -p alr-cli --no-default-features -e normal --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

### Start Qdrant via Docker
```bash
docker compose up -d
docker compose ps
curl http://localhost:6333/readyz
```

### Run the Demonstrations
```bash
# Phase 1 demonstration (Autonomous Snake)
cargo run -p alr-cli -- demo

# Phase 2 demonstration (Autonomous Customer Support with Qdrant)
cargo run -p alr-cli -- phase2-demo

# Phase 3 demonstration (Autonomous Real Browser)
cargo run -p alr-cli -- browser demo

# Phase 4 demonstration (External Systems and Real Connectors)
cargo run -p alr-cli -- external-demo

# Snake Visual Mode (Computer Vision + Keyboard)
cargo run -p alr-cli -- snake --mode visual

# 500-task external benchmark with Holdout
cargo run -p alr-cli -- support benchmark --tickets 5000

# Multi-Asset Quantitative Trading Desk (7 Coins + Web Cockpit)
cargo run -p alr-cli -- trading-desk --port 3800 --capital 50000

# Web Cockpit launcher in Google Chrome
node scripts/launch_trading_desk.js
```

---

## 5. Caveats and Known Pitfalls

1. **Offline Tests vs Real Services**:
   * The Qdrant integration test detects whether port 6333 is active. If Docker is not running, it skips the call without failing the suite.
   * Every connector and external test has a mock implementation and deterministic contracts for running in isolated environments without internet.
2. **Mandatory Post-Condition Verification**:
   * Never consider a write action complete based only on the request's HTTP status. Every mutation must be validated against the subsequent state read from the external system.
3. **Rejected Semantic Strategies**:
   * Semantic ranking in `Choice` (28.2% vs 53.0% lexical) and NLI reranking (27.0%) were measured and **rejected**; do not promote them to default without an independent measurement.
   * NLI escalation in `Noul` raises coverage (76→86%) without gaining affirmative precision; it remains optional.
   * The encoder reads the **message**, not the state's JSON envelope (`semantic_query_text`); measuring the envelope destroys accuracy.
4. **Calibration on the Service Path**:
   * Artifacts are validated on load (schema, SHA-256, engine compatibility, monotonicity). Rejection degrades to `calibration_status = rejected`, never to an invented confidence.
   * Calibration never changes the predicted label nor authorizes an action (`action_authorized` is always `false`).
5. **Entity Independence**:
   * The learning path uses `mask_entities`; the security path uses `tokenize` on the raw text. Authorization may never depend on the masked form.
6. **Sealed Partition**:
   * `sealed_final` may only be run once, by a frozen candidate. Experiment runners must skip that partition explicitly (`if partition == "sealed_final" { continue; }`), as `v4_choice` and `v4_noul` do today.
   * The v2 partition was already consumed by mistake in this round; any future number on it is a second look, not a clean holdout.
7. **Secret Redaction**:
   * When extending the runtime with new connectors or external APIs, make sure tokens and passwords flow through `SecretRef`, allowing `SecretRedactor` to keep logs free of leaks.

---

## 6. Next Major Planned Evolution (Phase 5)

* **Phase 5: Local Intelligence and Model Distillation (Local Models / ONNX)**:
  * Progressively remove not only the dependency on tool calls or skills, but also the dependency on external models for certain classes of fast decision using compact distilled neural models running directly on local CPU/GPU.