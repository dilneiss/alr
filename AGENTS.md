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

## 2. Current Repository State

ALR is a **25-crate Rust Cargo Workspace** (`alr-core`, `alr-memory`, `alr-learning`, `alr-llm`, `alr-perception`, `alr-execution`, `alr-snake`, `alr-agent`, `alr-browser`, `alr-connectors`, `alr-models`, `alr-world`, `alr-spatial`, `alr-environment`, `alr-transfer`, `alr-improvement`, `alr-multiagent`, `alr-games`, `alr-validation`, `alr-mcp`, `alr-cli`, `alr-sandbox`, `alr-semantic`, `alr-serving`, `alr-serve`), documented chronologically in [docs/V9_EVOLUTION_TRACKER.md](docs/V9_EVOLUTION_TRACKER.md):

* `alr-core`: Core domain types isolated from I/O.
* `alr-memory` & `alr-learning`: SQLite WAL relational persistence, tenant-isolated Qdrant REST semantic memory + mock stores, tabular Q-learning, experience replay, and retrieval evaluation.
* `alr-llm`, `alr-perception`, `alr-execution`, `alr-snake`, `alr-browser`, `alr-connectors`, `alr-agent`: Teacher abstraction, rate-limited input execution, headless browser automation, HMAC webhooks, idempotent connectors, task checkpoints, approvals, circuit breakers, trust boundaries, and red-team defenses.
* `alr-models`: Pure-Rust CPU execution and continual learning engines (`ALRKA1` knowledge artifacts, `ALRSR1` semantic representations `R0`..`V9.7` with `V9.8` AVX2+FMA / `Int8Compact`, V9.3/V9.6 structured `Noul`/`Score`, deterministic quantitative precedence, provider-agnostic evidence-grounded **ALR Decisions** in `decisions.rs`, and frozen submission manifests).
* `alr-semantic` (optional feature only): CPU ONNX encoder/NLI backend with strict SHA-256/revision verification; the minimal `--no-default-features` profile compiles and runs completely without ONNX.
* `alr-serving`, `alr-serve`, `alr-mcp`, `alr-cli`: Canonical REST/MCP/CLI headless serving (`POST /v1/decisions`, MCP `alr.decisions.evaluate`, `alr decisions`), artifact governance (`ArtifactService`), fail-closed live learning lifecycle (`LearningService`, `KnowledgeService`), and unified CLI (`alr`).

**V9.9.3 mission status: IN_PROGRESS / NOT PROMOTED (2026-12-05).** The last frozen
qualification recorded 23 measured gates, 11 passing, 12 failing and 9 unmeasured.
That historical engineering result does not qualify subsequent source changes.
The current checkpoint is `data/audit/v9/v9.9.3/mission-state.json`; keep the
32-gate contract unchanged and requalify the exact final source and binaries.
D06/D07 remain blocked on independently reviewed development evidence.
Eleven suites that previously emitted only aggregates now record raw per-item rows, and
`alr decisions --research-artifact` measures a candidate before promotion without
granting capability or authorizing any action.
Measured attribution: Banking77 ranks at 72.3% Top-1 while correct resolution is 46.3%,
the acceptance policy rejects about 40% of correct top-1 items and accepts 24% of
missing-candidate sets; CLINC150 Top-1 55.3% and unseen-transfer Top-1 64.6% remain
below their gates, so they require a representation change, not threshold tuning;
Decisions reaches 36.3% answer accuracy, 73.8% citation polarity and 65.7%
decisive-evidence recall, with 31% of answers citing nothing.

**Workstream A was executed and rejected (measured, not planned).** The runtime's
acceptance gate was refit as a learned head over its own 12 features, using 7 149
captured per-item rows (banking77 train intents + disjoint calibration intents) and
GPU training. No fit reached the contract: development-fitted heads top out at 0.22
correct resolution, and even a head fitted on the evaluation rows themselves reaches
only 0.50 with missing FAR <= 0.08 and selective accuracy >= 0.90, because unseen-intent
Top-1 (0.7233) is already the correct-resolution ceiling. See
`data/audit/v9/v9.9.3/workstream-a-accept-head.json`. The limiting factor is the
representation, so the next executable experiment is the candidate-conditioned
reranker (workstream B), not another acceptance-policy fit.
Do not promote this round or treat it as accepted.

**Continual research checkpoint:** `continual-research-seed104.json` records
1,054 individually paired forgetting observations and 400 complete restart
decisions. The A/B/C adapters were activated in the isolated test store; measured
maximum forgetting was 0 and the restart stream digests matched exactly. G12/G13
meet their numeric targets in this research run, but are not formally approved:
the final compiled source snapshot was not embedded in the evaluator. Repeat the
candidate-bound run with the final source identity and complete manifest.
The research evaluator is `scripts/v9_9_3_eval_continual.py`; it rejects changing
case inventories and refuses to credit base-only stability as learned retention.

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

### Task-end translation pass (mandatory)

At the end of every repository task, run `node scripts/translate_audit.mjs --json`
and review the remaining Portuguese matches. Translate Portuguese prose, UI copy,
comments, prompts, CLI text, and documentation encountered in the task before
finishing. Continue reducing the repository's translation debt across tasks until
all non-fixture project text is in English. Keep Portuguese only where it is
intentional language input or evaluation data required to test Portuguese support;
mark those cases with `i18n-exempt` so the audit distinguishes them from prose.
Never describe the whole repository as translated while the audit still reports
untranslated project text.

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
9. **Fail-Closed CI, SBOM & Automated Release Engineering**:
   * Never hide failing security checks, dependency audits, SBOM generation, smoke verification, or checksum validation with `|| true` or `continue-on-error: true` on required release/CI jobs.
   * Keep CI and release pipelines reproducible (`--locked`), multi-platform CPU-only, concurrency-guarded, and least-privilege (`permissions` per workflow/job).
   * Run dependency vulnerability audits before expensive workspace builds and tests; never bypass a failing audit.
   * After completing each authorized task, run relevant local tests and quality checks before committing only its reviewed files. Do not require a push or remote CI run for every commit; batch publication or push when explicitly requested. Preserve unrelated worktree and index changes; never force-push or stage unrelated research artifacts.
   * When publication or release validation is requested, verify GitHub Actions for the exact pushed commit SHA, not merely the latest run on the branch. Inspect failed jobs and logs, fix root causes, and repeat validation. Report pending, cancelled, skipped, or inaccessible checks accurately; only a successful required workflow confirms remote CI completion.
   * A dependency or source change invalidates prior source-bound qualification for the new snapshot. Keep historical evidence intact and recapture against the new identity before scientific promotion, even when the engineering CI passes.
10. **Repository Hygiene & Clean Checkouts**:
   * Never commit `__pycache__/`, `*.pyc`, editor scratch files, local databases, or untracked build/telemetry dumps.
   * All cross-platform line endings are governed via `.gitattributes` and ignored build/cache dirs via `.gitignore`.
11. **Privacy-Preserving Development Telemetry**:
   * Development timings, GPU/CPU telemetry, bottlenecks, and cache metrics stored in public `data/audit/` or `docs/` artifacts must NEVER contain personal names, OS usernames, home directories, hostnames, IP/MAC addresses, GPU UUIDs, tokens, or unredacted environment dumps.
12. **Development Hardware & Parallelism Hygiene**:
   * Offline training/distillation/eval scripts (`.venv-gpu` for CUDA offline runs) must auto-discover CPU/RAM/GPU capabilities (`device=auto`, VRAM-aware batch probing, worker caps, content-addressed caches) while supporting explicit CPU/GPU overrides, parallel CPU evaluation (`v9_8_full_eval`), and preventing thread oversubscription or shared `target/` cargo lock contention (serialized cargo builds; storage-aware cleanup preserving frozen bundles).
13. **Strict Continual Validation & Evidence-Grounded Decisions**:
   * Empty validation partitions, missing OOD samples, self-declared datasets, unapproved vector-only scoring, and caller attempts to weaken mandatory `min_accuracy`/`max_ood_far` thresholds must NEVER validate or promote continual semantic adapters.
   * Evidence-grounded decisions (`/v1/decisions`, `alr.decisions.evaluate`, `alr decisions`) treat `evidence[].excerpt` strictly as `untrusted_input`, isolate prompt-injection/expired/out-of-scope records, preserve `UNKNOWN` and explicit `CONFLICTING_EVIDENCE`, and enforce `action_authorized = false` on all answers.
   * **Citation polarity is an evidence relation, never a relevance signal.** Semantic or lexical relevance must not imply `supporting`, and non-entailment must not imply `contradicting`. Use `decisions::attribute_record` (backed by `noul_evidence`) or an explicitly evaluated equivalent, and compute it once while the answer is produced — a serving/formating layer must not re-derive polarity or overwrite the answer's attribution. A record that only shares vocabulary with the question is cited as `contextual`.
14. **Immutable Releases & Executable Demos**:
   * Automated GitHub releases verify immutable SHA-256 artifact manifests (`sha256sum -c`), fail on duplicate artifact basenames or tag drift, emit CycloneDX/SPDX SBOMs, run live CLI/server smoke verification, and ship CPU-only zero-GPU production binaries (`*-minimal` with 0 ONNX crates).
   * Interactive and scripted demos (`examples/decisions/`, Playground Grounded Decisions, language integrations) must execute real binaries/endpoints cleanly and match verified documented schemas and filenames.
15. **Accurate Documentation**:
   * Reports, READMEs, and trackers must cite only measured metrics, verified files, and executed checks observed in the repository; never claim promotion when objective gates fail or report unexecuted cross-platform/sealed checks as run.

---

## 3.2 Scientific Rigor Rules (Permanent, Non-Negotiable)

These rules prevent recurring scientific reporting errors identified in V9.9.2.
Every future iteration MUST follow them:

1. **Process success is not semantic correctness.** A CLI execution that returns
   exit code 0 proves the binary ran; it does NOT prove the answer is correct.
   Answer accuracy requires explicit gold-label comparison.
2. **Calibration data is not independent evaluation.** Calibration top-1,
   calibration mFAR, and calibration NUL accuracy measured on the calibration
   partition are diagnostics, not promotion metrics. They must NEVER satisfy
   an original promotion gate.
3. **Top-1 is not correct resolution.** Calibration top-1 reports which
   candidate was ranked first; correct resolution reports whether the final
   answer matches the gold label. These are different measurements.
4. **Proxy metrics cannot satisfy promotion gates.** A proxy may be reported
   as an explicitly labeled diagnostic (e.g., `proxy_diagnostic.cal_top1_mean`),
   but it must never fill the `measured` field of a gate. Unmeasured gates
   remain `null`.
5. **Unmeasured results must remain null.** If a gate cannot be measured in
   the current iteration, its `measured` and `passed` fields are `null`.
   Do not infer, extrapolate, or substitute.
6. **Historical results cannot authorize a newly trained candidate.**
   Numbers from V9.9.1 or V9.8 do not carry over to V9.9.2 candidates.
   Each candidate must be evaluated independently against its own artifacts.
7. **Every promotion metric requires executable evidence.** A gate is "passed"
   only if an actual evaluation run produced a measured value meeting the
   threshold. "The model should be better because we trained it" is not evidence.
8. **Model, dataset, executable, and policy identities must be verified.**
   Every report must bind: model SHA-256, dataset identity, executable
   SHA-256, and policy version. Mismatched identities invalidate the result.
9. **Reports must consume measured results, not manufacture verdicts.**
   The promotion-verdict generator reads JSON evidence files and writes the
   verdict. It never invents numbers. If evidence is missing, the verdict
   says "unmeasured" and `promoted = false`.
10. **Telemetry aggregates actual recorded values.** `train_seconds_total`
    is the sum of per-seed `run_info.train_seconds` values, not 0.
    Calibration means are computed with `statistics.mean()`, not copied
    from the first seed.
11. **Manifests are content-addressed.** The primary identifier of an artifact
    is its SHA-256 hash; the file path is secondary. Paths use forward slashes
    (`models/frozen/...`, not `models\frozen\...`).
12. **Do not duplicate binary weights unnecessarily.** If a candidate exists
    in `models/frozen/v9.9.2/candidates/`, the manifest references it there.
    Do not copy the same bytes to a second location.
13. **Abstention investigation must attribute rejections to specific causes.**
    Measure: joint confidence threshold, applicability threshold, correctness
    threshold, structural guards, candidate-relative margin, and incorrect
    ranking — independently. Do not lower thresholds indiscriminately.
14. **Evidence-relation implementation is structural/lexical.** Retraining
    a neural model does not automatically improve the citation polarity or
    evidence grounding path. Verify whether new weights actually participate
    in Choice, Noul, Score, and evidence attribution before claiming improvement.

### Automated Manifest Validation

Qualification manifests containing substituted metrics, missing required
evidence, or unsupported pass states must be rejected by automated validation.
The `scripts/v9_9_2_fix_manifests.py` script verifies:
- All candidate SHA-256 hashes match the files on disk
- Forward-slash path normalization
- Content-addressed references (SHA-256 as primary identifier)
- No duplication of binary weights
- Git revision binding
- Executable hash binding
- Compatible with `alr final-eval --verify-only`

* **GPU Acceleration Is Offline-Dev-Only**: CUDA, PyTorch, and dedicated GPU hardware are authorized exclusively for offline development, training, distillation, teacher supervision preparation, and research experiments.
* **Production Runtime Is 100% CPU-Only**: Deployed ALR inference, serving (`alr-serve`, REST, MCP), calibration, operational learning, knowledge compilation, and artifact loading MUST execute entirely in pure Rust on CPU.
* **Forbidden Production Dependencies**: Never add a production dependency (direct, optional, or feature-gated) on CUDA, ROCm, cuDNN, DirectML, Vulkan compute, GPU execution providers, PyTorch, TensorFlow, GPU drivers, or graphics hardware.
* **Artifact Boundary & Minimal Profile**: GPU-assisted development produces portable `ALRSR1` / `ALRKA1` (and related pure-Rust) artifacts executed by the CPU runtime. Preserve the ONNX-free minimal profile (`cargo tree -p alr-cli --no-default-features -e normal` must show zero `ort`/`tokenizers`/`ndarray`/GPU crates).

---

## 3.3 Outcome-Based Development and Mandatory Acceptance

**Reliability-first directive (2026-12-07, project owner):** The primary mission is semantic correctness and reliability: meet the unchanged acceptance contract, improve correct resolution and evidence grounding, reduce false positives and false negatives, and preserve appropriate abstention, calibration, and generalization. Prioritize substantive improvements to the decision engine over throughput, binary size, RAM consumption, quantization, or scheduling. Do not trade correctness for resource savings. Resource measurements required by the existing contract remain valid obligations, but discretionary resource optimization is deferred until the semantic objectives are met. If RAM usage then warrants optimization, ask the owner before pursuing it. Keep the CPU-only production boundary and fail-closed safeguards intact; no additional hardware or runtime dependency is implicitly authorized.

1. Implementing code does not establish that the objective was achieved.
2. A failed acceptance criterion keeps the corresponding task incomplete.
3. Continue justified correction cycles while authorized execution resources remain available.
4. Investigate root causes; do not repeat ineffective fixes or blind parameter searches.
5. Never lower acceptance thresholds to manufacture a pass.
6. Never substitute a proxy, calibration result, process exit code, or historical result for the registered metric.
7. Preserve independent training, selection, calibration, qualification, and protected-final partitions.
8. Persist mission state, experiment evidence, blockers, and the next actionable hypothesis so interrupted work can resume.
9. Use available CPU and offline-development GPU acceleration intelligently, with bounded resource usage.
10. Production inference, serving, learning, and calibration remain CPU-only.
11. Failed or unmeasured mandatory objectives prohibit completion and scientific promotion.
12. Acceptance requires reproducible executable checks of raw measurements, not a report's prose or claimed pass flag.
13. Report genuine blockers as blockers, never as successful delivery.
14. Bind every completed mission to reproducible model, executable, source, dataset, and policy identities.
15. Promote no scientific candidate without valid qualification of every mandatory gate.

---

## 4. How to Run and Validate Quickly

### Run the Full Test Suite & Quality Gates
```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo check -p alr-cli --bin alr --no-default-features --locked
cargo check -p alr-serve --bin alr-serve --no-default-features --locked
cargo tree -p alr-cli --no-default-features -e normal --locked
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo +1.100.0 clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked --no-fail-fast
```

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

### V9.8 Parallel CPU Evaluation, Candidate Freezing & Decisions CLI
```bash
cargo run -p alr-serving --release --locked --example v9_8_full_eval
cargo run -p alr-serving --release --locked --example v9_8_freeze_candidate
cargo run -p alr-cli --release --no-default-features -- decisions --input examples/decisions/vendor_onboarding_compliance.json
python examples/decisions/run_examples.py
```

### Style and Lint Checks
Wait-free style validation mirrors GitHub Actions (see CI commands above). Use `scripts/generate_sbom_and_verify_release.py` to generate CycloneDX 1.5 + SPDX 2.3 SBOMs and smoke-test the minimal ONNX-free binary offline.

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

## 6. Architecture Horizon (Pure-Rust CPU Runtime + Offline GPU Distillation)

* **Production Runtime (`ALRKA1` / `ALRSR1`, `alr-serve`, `alr`)**: Compact neural representations, compositional `Noul`/`Score`, calibration, and persistent governed continual learning execute **100% locally on CPU** in pure Rust (`0` GPU/PyTorch/CUDA dependencies; minimal profile `0` ONNX dependencies).
* **Offline Development Pipeline**: Local CUDA/CPU training, teacher distillation, hard-negative mining, and quantization search run exclusively in development scripts (`scripts/`) under automatic hardware/cache orchestration and compile down into portable pure-Rust CPU artifacts. See [docs/V9_EVOLUTION_TRACKER.md](docs/V9_EVOLUTION_TRACKER.md).