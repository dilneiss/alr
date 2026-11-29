# ALR V8 — Evolution Tracker

**Mission:** *Learn once. Decide locally.*
**Audit baseline:** `72aeaf9fdc783e4de5079fa46bb5699bf07a186f` (`main`), worktree snapshot `72aeaf9fdc78-447935f3512b0219b430bb50`
**V8.2 audit baseline:** `67b1d3351b9317ee20e2d74ed81e0ed0e833df08` (`main`)
**V8.3 baseline:** `78052cc61f8f53aa820ea63d2bdc921ca7eb77da` (V8.2 commit) with the complete V8.3 worktree uncommitted; hashes in `data/audit/v8/v8.3-baseline.json`
**Toolchain:** `rustc 1.98.1`, Windows `x86_64`, 20 logical CPUs
**Evidence root:** `data/audit/v8/` · **Reports:** `docs/reports/v8-*.md`, `docs/reports/v8.1-massive-index-final-report.md`, `docs/reports/v8.2-headless-architecture-audit.md`, `docs/reports/v8.2-headless-runtime-final-report.md`

**V8.4 baseline:** `4b576ecb06174f15b4e2c25fe890bfcb92167855` (`main`); V8.4 worktree uncommitted, snapshot `048fbf2bec5cdb59` (measurement-time) in `submission-manifest.json`

**Iterations:** V8.0 (massive index v2, evidence reconciliation) → V8.1 (index correctness, exact-preserving retrieval, incremental segments) → V8.2 (headless runtime: dependency isolation, canonical REST/MCP, governed lifecycle over HTTP) → V8.3 (unified knowledge artifact) → **V8.4** (trustworthy evidence, INT8 semantic profiling, compact verifier, production cascade). V8.1 artifacts: `v8.1-index-correctness.json`, `v8.1-incremental-index.json`, `v8.1-scaling.json`, `v8.1-regression.json`. V8.2 artifacts: `v8.2-baseline.json`, `v8.2-dependencies.json`, `v8.2-binary-footprint.json`, `v8.2-runtime-performance.json`, `v8.2-transport-parity.json`, `v8.2-headless-e2e.json`, `v8.2-resource-limits.json`, `v8.2-docker.json`, `v8.2-regression.json`. V8.3 (unified knowledge artifact) artifacts: `v8.3-baseline.json`, `v8.3-security-preconditions.json`, `v8.3-artifact-format.json`, `v8.3-compression-pareto.json`, `v8.3-open-world.json`, `v8.3-calibration.json`, `v8.3-migration.json`, `v8.3-runtime-performance.json`, `v8.3-headless-e2e.json`, `v8.3-parser-security.json`, `v8.3-regression.json`; frozen candidates in `models/frozen/v8.3/`; report `docs/reports/v8.3-unified-knowledge-final-report.md`. V8.4 artifacts: `v8.4-baseline.json`, `v8.4-evidence-integrity.json`, `v8.4-semantic-profile.json`, `v8.4-quantization.json`, `v8.4-encoder-comparison.json`, `v8.4-compact-verifier.json`, `v8.4-open-world.json`, `v8.4-cascade.json`, `v8.4-memory.json`, `v8.4-headless-e2e.json`, `v8.4-regression.json`; frozen candidates in `models/frozen/v8.4/`; reports `docs/reports/v8.4-semantic-architecture-audit.md`, `docs/reports/v8.4-evidence-integrity.md`, `docs/reports/v8.4-semantic-efficiency-final-report.md`. V8.5 (autonomous learning) artifacts: `v8.5-baseline.json`, `v8.5-teacher-integration.json`, `v8.5-teacher-reliability.json`, `v8.5-matched-learning.json`, `v8.5-progressive-learning.json`, `v8.5-contamination.json`, `v8.5-retrieval-quality.json`, `v8.5-open-world.json`, `v8.5-knowledge-consolidation.json`, `v8.5-headless-e2e.json`, `v8.5-runtime-performance.json`, `v8.5-regression.json`; frozen candidate in `models/frozen/v8.5/`; reports `docs/reports/v8.5-autonomous-learning-architecture-audit.md`, `docs/reports/v8.5-autonomous-learning-final-report.md`.

Status vocabulary (§54): `validated` · `partial` · `negative` · `blocked` · `rejected` · `pending` · `in_progress` · `deferred_by_maintainer`.

> **Read this first.** V8 implemented and measured **one** track end-to-end (Track C, massive knowledge scaling) plus the P0 evidence reconciliation. V8.1 then closed the two defects that made that track unsafe to ship: the real-data coverage regression (P2.11) and the mandatory full-index rebuild (P2.8). V8.2 delivered the second track end-to-end: **the headless serving runtime** (P1.1–P1.10), without a second intelligence implementation. V8.3 delivered the third: **a unified, integrity-checked knowledge artifact with integrated rejection and a governed lifecycle** (P3.1–P3.10), including a fix for a confirmed impersonation defect in V8.2's actor header. Its accuracy and natural-FAR research targets were **not** all met and are recorded as such. Every other track is listed as `pending` or `blocked` with the concrete reason, and is **not** marked complete because V8.2 finished. Nothing below is marked `validated` without an artifact under `data/audit/v8/`.

---

## 1. P0 — Establish truth

| ID | Task | Status | Evidence / reason |
|---|---|---|---|
| P0.1 | Audit repository state (HEAD, 23 crates, production paths) | validated | `git rev-parse HEAD` = `72aeaf9f…`; `crates/` contains 23 workspace members; `CompiledDomainIndex` is reachable from `continuous_learning::ConcurrentSkillRegistry` and the CLI learning lab |
| P0.2 | Reproduce V7 baselines | partial | Verified: continual learning 88.55%/1.93%/2.39pp/48.11%, cache 0.7 µs, JEV 40.9 µs p50, compression accuracies, soak 332,533 req/0 err, Docker ELF 17.13 MiB. **Not reproduced:** SystemOne 8.67 µs mean (artifact says 51.52 µs mean, 40.7 µs p50) |
| P0.3 | Evidence reconciliation (12 findings) | validated | [docs/reports/v8-evidence-reconciliation.md](reports/v8-evidence-reconciliation.md), [data/audit/v8/v8-evidence-reconciliation.json](../data/audit/v8/v8-evidence-reconciliation.json) |
| P0.4 | Freeze V7 artifacts into `models/frozen/v7/` | blocked | No trained V7 classifier weights, calibration bundles, cascade configs or continual checkpoints are stored in the repository — only metrics. Freezing would require reconstructing artifacts, and reconstructed weights are not identical to the originals (explicitly disallowed to claim as such) |
| P0.5 | Evaluator support for every artifact format (ALRCS1/ALRCS2/CompressedSparseV2/CompiledDomainIndex/OW-V3/calibration/cascade/checkpoints/ordinal/predicates) | **reconciled: resolved in V8.9** *(historical V8.0–V8.8: blocked)* | `v8.9-evaluator-support.json`, `v8.9-candidate-inventory.json`: unified V5–V8.5 loader (`27/30` evaluable, `3/30` snapshot bundles explicit `Unsupported`); `sealed_final` kept unread |

## 2. P1 — Architectural foundations (headless runtime)

| ID | Task | Status | Evidence / reason |
|---|---|---|---|
| P1.1 | Headless serving binary (`alr-serve`) separated from `alr-cli` | **validated** | `crates/alr-serve` (serve/doctor) + `crates/alr-serving` (config, auth, limits, REST, MCP, lifecycle). Windows minimal executable **4,399,104 B = 4.20 MiB** (SHA-256 `1f304595b0e5…`); artifact `v8.2-binary-footprint.json` |
| P1.2 | Runtime profiles `headless-minimal` / `headless-semantic` / `full` | **validated** | Cargo features: minimal (no ONNX) and `semantic` (links `ort`/`tokenizers`/`ndarray`); full runtime unchanged. Measured packages: **98** minimal, **200** semantic, **241** full (`v8.2-dependencies.json`) |
| P1.3 | Measured headless footprint (§10 targets) | **validated** | Cold start to ready **61.6 ms**, idle RSS **7.13 MiB**, peak **8.33 MiB**, 30,953 req/s at 0 errors, REST server-side p50 **32.0 µs**, MCP p50 **164.6 µs** (`v8.2-runtime-performance.json`) |
| P1.4 | Dependency reduction / feature gating of applications | **validated** | Minimal graph has no `alr-browser`, `alr-games`, `alr-snake`, `alr-perception`, `alr-connectors`, `alr-agent`, `alr-cli`, `ort`, `tokenizers`, `ndarray`, `image`, `rusqlite` |
| P1.5 | Validated serving configuration (`ALR_*`) | **validated** | `alr-serving::config`; invalid values are hard errors naming the variable; remote bind without `ALR_API_KEY` refused; credentials never logged (`v8.2-baseline.json` summary is redacted) |
| P1.6 | Canonical REST preserved (`/v1/systemone`, `/api/v1/decisions`, `/health`) | **validated** | Byte-identical to the full runtime on matched input; typed responses keep `f32` wire formatting (`tests/v8_2_headless_runtime_tests.rs`) |
| P1.7 | Canonical MCP (`initialize`, `tools/list`, `tools/call` → `alr.decide`) | **validated** | `alr-serving::mcp` shares `AppState` with REST; `alr.decide` result byte-identical to `alr-mcp`; per-request `calibration_dir`/`engine_version` rejected so the V7 per-request cache cannot return |
| P1.8 | Governed knowledge lifecycle over HTTP | **validated** | propose → validate → promote (self-approval refused) → serve → rollback/revoke; `alr-serving::knowledge` on `CompiledSkillStore` + `ConcurrentSkillRegistry`; 22/22 end-to-end steps against the release binary (`v8.2-headless-e2e.json`) |
| P1.9 | Revocation consistency and cache invalidation | **validated (documented boundary)** | Revocation publishes a new generation and bumps the decision cache epoch; a reader that acquired an older snapshot may finish that snapshot. High-assurance header checks are **not** implemented — see report §13 |
| P1.10 | Transport parity matrix | **validated** | Full REST / headless REST / full MCP / headless MCP / canonical engine compared on winner, Noul, Score, confidence, distribution, model and calibration (`v8.2-transport-parity.json`) |
| P1.11 | Low-resource container matrix (1 vCPU / 128 MiB … 2 GiB) | **blocked** | Docker daemon and cgroups unavailable on this host. Logical budgets were exercised instead: body limit 413, concurrency 503, knowledge budget 507 (`v8.2-resource-limits.json`) |
| P1.12 | Headless Docker image | **blocked** | `deploy/Dockerfile.headless` written (multi-stage, non-root uid 10001, volume, healthcheck); not built or run because the Docker engine is not running (`v8.2-docker.json`) |

## 3. P2 — Knowledge scalability

### 3.1 V8.0 baseline (kept for the record)

| ID | Task | Status | Evidence |
|---|---|---|---|
| P2.1 | Profile the real 1..1,000+ skill execution path, stage by stage | validated | Fanout cost measured separately from evidence bookkeeping (all-shared 1,000 skills: 144.5 µs exhaustive vs 20.7 µs retrieval at identical posting work) |
| P2.2 | Massive Skill Index V2 (selective-term-first retrieval + exact rerank) | validated → superseded by P2.12 | `compiled_store.rs::MassiveProtoIndex`; V8.0 engaged at ≥512 prototype skills, V8.1 at ≥64 |
| P2.3 | Sound bound for skills the shortlist never visited | **rejected as a decision input** | The V8.0 bound (`0.55·Σ qw·max_w + 0.45·Σ qw`) over-estimated the real runner-up (0.90–1.00 vs 0.55–0.60) because `term_max_weight` comes from a different class than the runner-up. It now serves only as a proof obligation in `Auto` and as the documented behaviour of `Approximate` |
| P2.4 | Exact vs approximate separation, with parity/recall/FAR/coverage reporting | validated | 3 modes × 5 families × up to 8 tiers; `v8.1-index-correctness.json` |
| P2.5 | Large-scale matrix 227 → 100,000 skills | validated | Tier-local queries at 512 / 1K / 2.5K / 5K / 10K / 25K / 50K / 100K; `v8.1-scaling.json` |
| P2.6 | Adversarial / worst-case high-fanout queries | validated | `synthetic_all_shared`: parity 1.000 at 100K, 2,568 µs (still above the 1 ms objective) |
| P2.7 | WAND / MaxScore / block-max posting-level pruning | pending | Not implemented; only skill-level pruning exists |
| P2.10 | Research targets for 1K/10K skills | validated | Auto p50: 8.9 µs @1K, 2.3–68.9 µs @10K, both under target |

### 3.2 V8.1 — what changed

| ID | Task | Status | Evidence |
|---|---|---|---|
| P2.11 | Root-cause and fix the real-data coverage regression | validated | Cause: the loose unseen bound was folded into the runner-up confidence. Fix: `RetrievalMode::Auto` treats the bound as a proof obligation and expands until the outcome is provably identical to exhaustive. Real 227 classes: coverage 0.3959 → **0.5318** (= exhaustive), parity 0.8641 → **1.0000**, recall 1.0000, false accepts 557 (unchanged) |
| P2.12 | Exact retrieval mode preserving exhaustive semantics | validated | `RetrievalMode::{Auto, ExactScan, Approximate}`; parity 1.0000 and coverage delta 0.00 pp on all 23 tiers; `preserves_exactness()` gates cross-segment verification so `Approximate` stays a real approximation |
| P2.13 | Opt-in approximate mode, measured separately | validated (negative result) | Parity 0.7368–1.0, recall 0.8333–1.0, coverage −26.3 pp worst case, 1.2–1.4× faster than exhaustive on shared vocabulary. Misses the 99.9 % recall objective and is never selected implicitly |
| P2.14 | Incremental index: immutable segments, shadows, generations, auto-compaction | validated | `DomainIndexSet` + `IncrementalDomainIndex`; single add 2.6 µs vs 66.3 ms full rebuild, replace 2.8 µs, batch of 32 41.2 µs, revoke 2.2 µs, memory amplification 1.03×, compaction 42→1 segments in 43.3 ms, 0 decision drift; `v8.1-incremental-index.json` |
| P2.15 | Production integration of the incremental index | validated | `ConcurrentSkillRegistry::promote_shadow_checked` / `rollback_atomic` / `revoke_atomic` publish deltas (`index_generation`, `index_segmented`, `compact_index`); registry test drives load → promote → rollback → concurrent inference → revoke → compaction against index-vs-store parity |
| P2.16 | Revocation consistency across stale indexes | validated | Revocation is a shadow in the owning segment; 0 visibility violations in the benchmark and dedicated tests; last-skill revocation publishes the empty-bank state |
| P2.17 | Flaky regression test `test_systemone_api_choice_noul_score` | validated | Root cause: a single cold sample in a debug build (SystemOne does not touch the index). Fix: 3 warm-ups + best of 9 against the unchanged 1000 µs budget; measured 183 µs, workspace gate green |
| P2.18 | Background compaction | pending | Compaction is synchronous inside the update that crosses `AUTO_COMPACT_SEGMENTS = 64`; readers see a ~43 ms spike at 10K skills |
| P2.19 | Posting persistence / crash-interrupted compaction | pending | The index is rebuilt from skills, not persisted; restart is measured as a fresh build (63.7 ms, 0 drift) |
| P2.20 | Segmented path for distilled-student banks | pending | Student banks remain `Legacy`: updates rebuild from the union of the published set (no data loss) but not incrementally |

## 4. P3 — Unified knowledge artifact

| ID | Task | Status | Reason |
|---|---|---|---|
| P3.1 | `ALRKA1` unified artifact (capabilities + vocabulary + classifier + prototypes + background head + calibration + rejection + provenance) | **validated** | Ten section types, deterministic bytes, bounded reader, capability cross-checks; 12 unit tests; 10 frozen candidates (`v8.3-artifact-format.json`, `models/frozen/v8.3/`) |
| P3.2 | Integrated rejection inside compressed artifacts | **validated (targets partially missed)** | Threshold-only baseline accepted 66.4–70.0 % of natural unknowns; integrated combiner cuts that to 6.0–12.0 % and near-topic to 2.5–5.2 %, selective accuracy 91.1–96.5 % (`v8.3-open-world.json`). The ≤ 5 % natural-FAR target is **not met** and 50-row CIs are wide |
| P3.3 | Compression-aware calibration / joint quantization | **validated** | Temperature refit on compressed scores: ECE 3.34–4.31 % → 1.10–2.22 %, NLL improves in every configuration; int8 is lossless against f32 on these splits (`v8.3-calibration.json`) |
| P3.4 | Artifact migration, independent section validation, signatures | **partial** | ALRCS2→ALRKA1 and ALRCS1→ALRKA1 preserve classes/vocabulary and agree 100 % on masked labels; missing components are recorded, not invented (`v8.3-migration.json`). Authenticated signatures are **not** implemented |
| P3.5 | Authentication and trust-boundary fix before artifact management | **validated** | `SEC-V83-1`: `x-alr-actor` was trusted as identity. Replaced by `ALR_PRINCIPALS` (actor+tenant+key→permissions), tenant-bound headers, explicit proxy trust; live spoof attempts return 403 (`v8.3-security-preconditions.json`, lifecycle tests) |
| P3.6 | Governed artifact lifecycle with REST/MCP parity | **validated** | import (path-confined, digest-bound evidence) → independent validation → promotion → rollback → revocation; importer ≠ validator ≠ promoter; atomic activation bumps the decision cache; 2 lifecycle tests plus 22 live steps |
| P3.7 | Artifact parser boundedness | **validated (fuzzing blocked)** | 21-case malformed corpus: all rejected, 0 panics, max 1.20 ms; `cargo-fuzz` unavailable on this host (`v8.3-parser-security.json`) |
| P3.8 | Headless runtime loads and uses unified artifacts | **validated** | Real release binary: 22/22 steps including corrupted/closed-world/FAR-policy refusals, unknown rejection, REST↔MCP identity, restart persistence, replacement, rollback, revocation (`v8.3-headless-e2e.json`) |
| P3.9 | Compatibility with the V8.1 massive knowledge index | partial | Artifact decisions use a dedicated governed path; promotion invalidates the decision cache and tenant isolation holds, but artifacts are **not** registered as skills in `CompiledSkillStore`. Default `RetrievalMode::Auto` is untouched |
| P3.10 | Frozen candidate availability and manifest | **validated** | 10 `.alrka` candidates with SHA-256, training/calibration config, dataset revision, seeds and split identifiers; no final-test access (`submission-manifest.json`) |
| P3.11 | Frozen final evaluator support for ALRKA1 | **reconciled: resolved in V8.9** *(historical V8.3: pending)* | Upgraded `FrozenModelArtifact` (`frozen_candidate.rs`) + `alr final-eval` (`7/7` dryruns on `dev_export` clones, zero `final_test` access) |

## 5. P4 — Semantic efficiency (V8.4)

V8.4 status classes: **implemented** (code + tests), **experiment executed**
(measured artifact), **target achieved**, **target missed**, **blocked**,
**deferred**. No row below is marked complete because a model is smaller.

| ID | Task | Status | Evidence / reason |
|---|---|---|---|
| P4.1 | Component-wise semantic RSS/latency profiling (§19) | experiment executed | `v8.4-semantic-profile.json`: cold 1,784.7 ms, first inference 6.305 ms, 5.68 ms @13 tokens → 127.97 ms @512, inference dominates; 1/2/4/8/16/32 clients measured. `v8.4-memory.json`: A–H matrix |
| P4.2 | Existing-runtime optimization (session pool, lazy load, truncation) | implemented | Bounded pool `ALR_SEMANTIC_SESSIONS` (default 2), explicit truncation counter, stage timings; 8-client throughput 176 → 336 rps at the cost of latency |
| P4.3 | FP32 / INT8 quantization evaluation | implemented + experiment executed | INT8 118,101,091 B (25.1 % of 470,268,510), load 557 → 184 ms, cosine 0.9894 mean / 0.9793 min, decision quality close but not identical; opt-in, not default |
| P4.4 | Alternative compact encoders | blocked | No second embedding architecture locally; two NLI graphs do not export pooled embeddings; no implicit download. Recorded in `v8.4-encoder-comparison.json` |
| P4.5 | Compact candidate-conditioned verifier | implemented + experiment executed | 265,733 / 266,719 B ALRKV1 + ALRKA1 section 12; 19.1–20.8 µs p50 at K=1; may only veto inside the low-confidence band. Dynamic criteria 10/10 original, 8/10 paraphrases, 10/10 order invariance, 10/10 and 9/10 missing-correct abstention |
| P4.6 | Candidate-conditioned verification at K = 1..20 | experiment executed | K=1 verification accuracy 41.2 % banking / 50.5 % CLINC with 56.5 % / 47.6 % abstention; precision among accepted 94.7 % / 96.4 %; recall is 1.0 only because the true label is injected |
| P4.7 | Open-world rejection improvement and frontier | target missed | Banking77 12.0 → 6.0 % natural FAR at 86.4 % coverage / 92.8 % selective; CLINC150 6.0 → 12.0 % at 88.0 % coverage / 94.6 % selective. No point meets natural ≤5 %, near ≤3 %, selective ≥95 %, coverage ≥85 % simultaneously; Pareto frontier published in `v8.4-open-world.json` |
| P4.8 | Compact verifier artifact integration (no ONNX) | implemented | Capability `compact_verification` requires `open_world`; section 12; veto-only; gated below 0.45 confidence. Minimal runtime still 98 packages |
| P4.9 | Production adaptive cascade T0–T6 | implemented + experiment executed | Shared `CascadeService` behind REST `/v1/cascade/decide` and MCP `alr.cascade.decide`; 1,622 banking / 1,750 CLINC validation rows: 71.5 % / 71.4 % resolved locally, 0 T4 escalations, 462 / 501 abstentions. V7 72.69 % not reproducible (weights/config absent) |
| P4.10 | Actual live runtime demonstration (§19) | implemented | `v8.4-headless-e2e.json`: 28/28 steps, minimal and semantic binaries, fabricated evidence refused, verified artifact promoted, REST/MCP parity, explicit abstention, restart persistence. Unseen paraphrase accepted as wrong intent — disclosed |
| P4.11 | Semantic performance targets (§20) | target missed | Semantic p50 ≤3 ms not met (INT8 short 3.27 ms; FP32 5.68 ms); peak RSS ≤300 MiB not met (604 MiB INT8, 1,637 MiB FP32+NLI); avoidance 100 % but resolution only 71.5 %, so no matched avoidance claim |
| P4.12 | Evidence trust boundary and ALRKA1 spec correction | implemented | `v8.4-evidence-integrity.json`; 12 attack classes refused through REST; 32-byte header / 48-byte entries with 32-bit offsets and lengths documented; format unchanged |
| P4.13 | Artifact ↔ V8.1 massive index unification | deferred | Artifacts remain a separate governed registry; promotion invalidates the decision cache and tenant isolation holds, but artifacts are not registered as skills in `CompiledSkillStore` |
| P4.14 | Linux/cgroup, Docker and fuzz verification | blocked | Docker pipe / Linux ELF unavailable; `cargo-fuzz` absent. Windows working sets only |
| P4.15 | Static INT8 / FP16 / mixed precision | deferred | Dynamic INT8 was sufficient to test the hypothesis; no CPU evidence that FP16 helps, and static calibration data was not justified |

## 6. P5 — Autonomous learning

| ID | Task | Status | Reason |
|---|---|---|---|
| P5.1 | Matched-protocol comparison of 8 learning regimes (§24) | **reconciled: executed in V8.5** *(stale pending row)* | See `data/audit/v8/v8.5-matched-learning.json` and `docs/reports/v8.5-autonomous-learning-final-report.md` |
| P5.2 | Teacher reliability layer (§25) | **reconciled: executed in V8.5** *(stale pending row)* | Offline `local_reference`/mock verified (`v8.5-teacher-reliability.json`, `v8.5-teacher-integration.json`); external HTTP calls remain blocked/opt-in |
| P5.3 | Feedback contamination sweep 0–30% (§26) | **reconciled: executed in V8.5** *(stale pending row)* | Bounded degradation verified (`v8.5-contamination.json`) |
| P5.4 | Knowledge acquisition lifecycle demo with decreasing teacher calls (§27) | **reconciled: executed in V8.5, re-run in V8.9** *(stale pending row)* | `v8.5-progressive-learning.json`; V8.9 600s soak & 24-step E2E re-verified live teacher + budget + compile + promote |
| P5.5 | Knowledge consolidation / memory-bounded learning (§28) | **reconciled: executed in V8.5** *(stale pending row)* | `v8.5-knowledge-consolidation.json` |

## 7. P6 — Generalization and hot path

| ID | Task | Status | Reason |
|---|---|---|---|
| P6.1 | ≥1,000 EN + ≥1,000 PT-BR diverse semantic suite (§30) | **reconciled: partial in V8.6** *(stale pending row)* | 496 bilingual rows (248 EN / 248 PT) in `models/frozen/v8.6/suite/` (below `>=2,000` goal) |
| P6.2 | Cross-domain / cross-language generalization (§31) | **reconciled: executed in V8.6 (targets missed)** *(stale pending row)* | `v8.6-cross-domain-transfer.json`, `v8.6-cross-language-transfer.json`, `v8.6-generalization.json` |
| P6.3 | Dynamic Choice/Noul/Score with unseen criteria (§32) | **implemented (V8.6/V8.7), accuracy limited** | Real request-time primitives with exact invariance; 53.7 % EN / 38.1 % PT Choice, Spearman 0.628 Score, 33/33 authored Noul. Research targets not met and not claimed by V8.8/V8.9 |
| P6.4 | Calibration-as-evidence (ECE/Brier/NLL/risk-coverage) (§33) | **reconciled: executed in V8.6** *(stale pending row)* | `v8.6-calibration.json` |
| P6.5 | Hot-path allocation elimination (`Vec<String>`, 139 substring scans, map cloning) (§34) | **partial (V8.7 profiled further)** | Bounded top-8 evidence allocation removed for large banks; V8.7 measured `-76.6%` dynamic allocs |
| P6.6 | Compiled structural intelligence (predicate bytecode/DAG) (§35) | pending | Not started |
| P6.7 | End-to-end request-path profile (§36) | **reconciled: executed in V8.7** *(stale pending row)* | `v8.7-hot-path-profile.json` and `docs/reports/v8.7-intelligence-performance-final-report.md` |

## 8. P7 — Operational reliability

| ID | Task | Status | Reason |
|---|---|---|---|
| P7.1 | Security review of changed V8 paths | partial | Reviewed by construction: the new path cannot introduce arbitrary execution (no code loading, only integer postings), revoked/inactive skills never enter the index, `action_authorized` untouched, no new I/O or deserialization. Not an independent audit |
| P7.2 | Fuzzing / property tests for new parsers | **partial (V8.8)** | 100,000 deterministic mutations across 5 parser targets (including the ALRKA1 artifact), 0 panics, 50.5 s. `cargo-fuzz` remains blocked (no clang/nightly); ALRCS1/2 and ALRKV1 not covered. `v8.8-fuzzing.json` |
| P7.3 | `cargo audit` / `cargo deny check` | **validated (V8.8)** | cargo-audit 0.23.0: 6 advisories in the V8.7 lock → 0 after remediation (rusqlite 0.41.1, url, webpki-roots, quinn); cargo-deny 0.22.2: advisories/bans/licenses/sources ok. One documented exception: RUSTSEC-2026-0543 (chrono unmaintained). `v8.8-dependency-security.json` |
| P7.4 | Staged soak 10m/1h/6h/24h | **partial (V8.8)** | Stage A executed: **600.2 s, 0 crashes**, RSS 11.3 → 13.1 MiB. 1 h / 6 h / 24 h not executed; no leak-freedom claim. `v8.8-soak.json` |
| P7.5 | Crash / recovery injection (§44) | **validated (V8.8)** | 28/28 checks: 5 SIGKILL cycles during learning/promotion/revocation, corrupt registry/learning state, missing blob, SIGTERM, 5 start/stop cycles. `v8.8-crash-recovery.json` |
| P7.6 | Docker build + live container verification | **still blocked (V8.8)** | No Docker daemon (`npipe:////./pipe/dockerDesktopLinuxEngine`) and no WSL/Linux host. `deploy/Dockerfile.headless`, `deploy/docker-compose.headless.yml`, `deploy/alr-serve.service` are unverified templates. `v8.8-docker.json` |

## 9. P8 — Final verification

| ID | Task | Status | Reason |
|---|---|---|---|
| P8.1 | Integrated demonstrations A–D (§49) through production paths | **validated (V8.7/V8.8)** | V8.7 46/46 on the release runtime; V8.8 production demonstration **17/17** including promotion, concurrent readers, revocation, restart, REST/MCP parity and bounded shutdown. `v8.8-production-e2e.json` |
| P8.2 | Full workspace regression gate | **validated (V8.8)** | fmt exit 0; clippy `-D warnings` exit 0; `cargo test --workspace --no-fail-fast --locked` exit 0 → **823 passed, 0 failed, 1 ignored across 129 targets** (V8.7 reference 815/0/1/129). The ignored wall-clock test passes separately in release (8.81 µs per decision). `v8.8-regression.json` |
| P8.6 | One inherited flaky debug assertion fixed | **validated** | `alr-agent::categorizer::tests::test_deterministic_rule_speed_and_accuracy` asserted a single cold sample `< 50 µs` while its own message documented a sub-millisecond budget; it failed at 51 µs. Now warm-up 3 + best of 9 against the documented 1000 µs budget |
| P8.3 | V7 vs V8 comparison | partial | Only for the knowledge-index dimension, and only on matched families |
| P8.4 | Freeze V8 candidates | **validated through V8.8** | `models/frozen/v8.6/`, `v8.7/` and now `v8.8/MANIFEST.json` (binary SHA-256, gate statuses, evidence-manifest digest) |
| P8.5 | Independent evaluation handoff | **reconciled: handoff ready in V8.9 (sealed run not executed by agent)** | Frozen evaluator V2 + `--verify-only` + `27/30` candidates checked; maintainer single-shot command recorded in `v8.9-independent-evaluation-handoff.json` |
| P8.7 | V8.3 regression gate | **validated (V8.3)** | fmt exit 0; clippy exit 0; `cargo test --workspace --no-fail-fast --locked` exit 0 → **720 passed, 0 failed, 1 ignored across 126 targets** (V8.2 reference 702 / 0 / 1 / 125). Minimal binary 5,037,056 B, 98 packages, no ONNX. Evidence: `v8.3-regression.json` |

## 10. Deferred by maintainer (§2)

| Item | Status |
|---|---|
| Website, SEO, marketing, landing pages | `deferred_by_maintainer` |
| Billing, SaaS platform, ALR Studio | `deferred_by_maintainer` |
| External directory submission, social campaigns, promotional integrations | `deferred_by_maintainer` |
| Publishing packages/releases/container images | `deferred_by_maintainer` |
| Playground / Learning Lab expansion | `deferred_by_maintainer` (preserved as-is) |

---

## 11. Honest scorecard

| Dimension | V8 objective | Achieved this session |
|---|---|---|
| Knowledge scaling at 1,000 skills | ≤ 50 µs | **8.9 µs** (unique) / **16.9 µs** (shared) ✅ |
| Knowledge scaling at 10,000 skills | ≤ 500 µs | **2.3 µs** (unique) / **68.9 µs** (shared) / **31.4 µs** (mixed) ✅ |
| 100,000 skills | ≤ 1 ms objective | **5.9 µs** (unique) / **378.5 µs** (shared) / **2,568 µs** (all-shared worst case) ⚠️ one family above target |
| Decision parity under retrieval | 100 % | **1.0000 on all 23 tiers**, coverage delta 0.00 pp, 0 additional false accepts ✅ |
| Real-data coverage under retrieval | no loss | 0.3959 → **0.5318** = exhaustive (was the V8.0 regression) ✅ |
| Incremental knowledge updates | no full rebuild | single add **2.6 µs** vs 66.3 ms rebuild, amplification 1.03×, 0 revocation violations ✅ |
| Approximate mode recall | ≥ 99.9 % | **0.8333–1.0**, coverage −26.3 pp worst case, opt-in only ❌ target missed |
| Regression gate | green | fmt 0, clippy 0, tests 680 passed / 0 failed / 1 ignored (121 targets) ✅ |
| No bypassed safety guard | zero | revocation + negative prototypes enforced and tested ✅ |
| Headless binary footprint (Windows minimal) | ≤ 12 MiB preferred / ≤ 10 MiB stretch | **4.20 MiB** ✅ stretch |
| Headless idle RSS / cold start | ≤ 20 MiB / ≤ 200 ms | **7.13 MiB / 61.6 ms** ✅ stretch |
| Headless REST warm latency | no regression vs V7 40.9 µs p50 | **32.0 µs** server-side p50 ✅ |
| Headless MCP warm latency | no regression | **164.6 µs** p50 (client-observed, JSON-RPC over HTTP) |
| Canonical decision parity | 100 % on matched tests | **exact** across full REST / headless REST / full MCP / headless MCP / engine ✅ |
| Headless dependency isolation | no application code linked | **98 packages; zero application crates** ✅ |
| Linux minimal / Docker image | ≤ 10 MiB / measured | **not measured** ❌ host is Windows only; Docker blocked |
| Low-resource container matrix | executed | **blocked** — no Docker/cgroups on this host |
| Semantic p50 / RSS | ≤ 3 ms / ≤ 300 MiB | **not attempted** ❌ |
| Continual learning ≥ 90%, forgetting ≤ 1% | — | **not attempted** ❌ |
| Joint artifact ≤ 5/8 MiB with ≤ 5% FAR | 2.15 / 5.89 MiB | size met ✅, natural FAR 12 / 6 % ❌ |
| Dockize/ARM64/soak/audit | executed | **blocked** ❌ |

**V8 is not complete.** It is a verified advance on one dimension — knowledge scaling — with the quality cost of retrieval measured rather than asserted, and a documented correction of twelve V7 evidence defects. V8.1 makes that advance safe to ship: the exact-preserving default reproduces exhaustive decisions on every measured tier, and knowledge updates are incremental. The worst-case all-shared workload, approximate-mode recall, background compaction and every non-scaling track remain open.

---

## 12. V8.5 — Autonomous learning, real teacher, consolidation

| ID | Task | Status | Reason |
|---|---|---|---|
| P9.1 | Typed teacher contract + evidence digest | **validated** | `alr-models::teacher`; 8 unit tests; failure taxonomy retryable only for timeout/transport |
| P9.2 | Real teacher executed offline | **validated** | `local_reference` supervised teacher: 273/400 = 68.25 % on held-out rows, interval [0.636, 0.727], explicit abstention out of domain; evidence `v8.5-teacher-integration.json`, `v8.5-teacher-reliability.json` |
| P9.3 | External LLM teacher | blocked | `teacher-http` compiles but was never executed: no maintainer-authorized credentials, paid calls forbidden by default. Not claimed as a pass |
| P9.4 | Persistent learning lifecycle | **validated** | 14 states, atomic store + audit ledger, dedup, contradiction quarantine, restart recovery; live 34/34 steps |
| P9.5 | Knowledge compiler (ALRKA1) | **validated** | weighted logistic + int8 + prototypes + background head + fitted combiner at FAR 0.03 / coverage ≥ 0.5; no calibrated-confidence claim |
| P9.6 | Independent validation and third-principal promotion | **validated** | proposer≠validator refused (403 live); promote requires accepted validation; rollback and revoke exercised live |
| P9.7 | Matched learning experiments L0–L7 | **validated (targets partially met)** | forgetting ≤ 1 pp and gap ≤ 2 pp met on both datasets; oracle ≥ 90 % and teacher-student ≥ 85 % missed at 20 shots/class; call reduction 38.9 % banking / 62.5 % clinc |
| P9.8 | Contamination resistance | **validated (bounded degradation)** | accuracy 0.6627 → 0.5225 worst case at 30 % rare-class corruption, FAR 0.013–0.041; governance rejections demonstrated in progressive stages 1 and 3 |
| P9.9 | Retrieval without oracle injection | **validated** | recall@1 0.693 / 0.795; accepted accuracy 0.728 / 0.824; FAR 0.025 / 0.063; verifier not retrained (documented gap) |
| P9.10 | Open-world measurement | **validated (targets partially met)** | coverage 0.859 / 0.918, natural FAR 0.030 / 0.065, selective accuracy 0.763 / 0.815 |
| P9.11 | Consolidation | **validated** | 78 classes in one 1.33 MiB artifact, 17,883 B/class, 216 ms compile, no deletions |
| P9.12 | Live end-to-end | **validated** | 34/34 steps against release binary, including cold start, teacher evidence, local answering without teacher calls, restart, contradiction, rollback, revoke |
| P9.13 | Performance / footprint | **validated (size target missed)** | 6.27 MiB minimal (target 6 MiB), 98 deps, p99 16.1 ms while compiling, 7.76 MB idle RSS |
| P9.14 | Freeze and manifest | **validated** | `models/frozen/v8.5/` with SHA-256 manifest for candidate, evaluation set, corpus, teacher evidence, calibration policy, regression, e2e, performance |
| P9.15 | Regression gate | **validated with disclosed caveat** | fmt 0, clippy 0, 781 passed / 0 failed / 1 ignored across 128 targets with `RUST_TEST_THREADS=2`; the unconstrained run fails only the pre-existing wall-clock `test_high_volume_stress_throughput` under full thread contention (passes in isolation). No assertion changed |

### V8.5 honest scorecard

| Dimension | V8.5 objective | Achieved |
|---|---|---|
| Teacher is real, not a mock | executed with measured accuracy | **68.25 %** on 400 held-out rows, explicit abstention, no invented calibration |
| Teacher never authorizes action | zero | T5 abstains; teacher cannot validate or promote; live run shows candidate data only |
| Learning persistence and recovery | restart-safe | generation and active candidate restored; `restart_recovery` ledger entry |
| Forgetting | ≤ 1 pp | **0.40 pp** banking, **0.02 pp** clinc (L7) |
| Gap to cumulative gold | ≤ 2 pp | **0.24 pp** / **0.10 pp** |
| Oracle ceiling | ≥ 90 % | 69.3 % / 71.0 % ❌ (20 shots/class) |
| Teacher-student | ≥ 85 % of oracle | 94.2 % / 98.6 % of oracle ✅; absolute 66.4 % / 70.0 % |
| Teacher call reduction | ≥ 60 % | 38.9 % banking ❌ / 62.5 % clinc ✅ |
| Selective accuracy | ≥ 95 % | 76.3 % / 81.5 % ❌ |
| Natural FAR | ≤ 5 % | 3.0 % ✅ / 6.5 % ❌ |
| Coverage | ≥ 85 % | 85.9 % / 91.8 % ✅ |
| Minimal footprint | ≤ 6 MiB | **6.27 MiB** ❌ |
| Live demonstration | all steps | **34/34** ✅ |
| External teacher, Docker/Linux, fuzzing | executed | **blocked** ❌ |

**V8.5 does not prove that a frontier LLM teacher improves the agent.** It proves the
governed machinery around a teacher: a real local teacher was measured, its replies
were quarantined, a compiled lesson had to pass independent validation and a separate
promotion, and the resulting artifact then answered unseen requests with no teacher
call. Absolute accuracy remains data-limited and is reported as such.

## 13. V8.6 — Generalisation, dynamic intelligence and governance correction

Scope: close the three governance findings in source and prove them live, add
request-time `Choice`/`Score`/`Noul` on the shared judge engine, and measure
generalisation on a bilingual controlled suite (English and Portuguese).

| ID | Item | Status | Evidence |
|---|---|---|---|
| P10.1 | SEC-V86-1 validator identity comes from the credential | **validated** | `rest::learning_candidates` / `learning_validate`, `PrincipalKind::Service`; live 403 on human, unpermissioned, cross-tenant and self validator |
| P10.2 | SEC-V86-2 feedback provenance ceiling | **validated** | `learning::supervision_ceiling`; above-ceiling claim 409; teacher supervision needs recorded teacher evidence |
| P10.3 | SEC-V86-3 evaluation dataset independence | **validated** | `DatasetTrust` in `alr-serving::artifacts`; self-declared dataset cannot produce `accepted`; approval + re-validation can |
| P10.4 | Live governance suite over REST and MCP | **validated** | 6/6 tests, `data/audit/v8/v8.6-governance-tests.log`; MCP exposes observation only |
| P10.5 | Description-driven `Choice` | **validated (accuracy limited)** | order invariance 40/40, identifier invariance 40/40, duplicate descriptions reported; 53.7 % EN / 38.1 % PT on covered rows |
| P10.6 | Rubric-aware `Score` | **validated (ordinal quality limited)** | monotone 24/24, range gap 0.0, direction gap 0.0; MAE 1.25, exact 16.7 %, 8/24 abstentions |
| P10.7 | Typed `Noul` on unseen propositions | **partially validated** | four-state API reachable; 5/12 agreement; `conflicting_evidence` never emitted on the authored contradiction |
| P10.8 | Bilingual concept lexicon | **validated** | +3.7 pp overall (65.3 → 69.0), G2 +11.1 pp, no model or download |
| P10.9 | Bilingual controlled suite | **partial** | 496 rows, 248 per language, 18 trained + 3 held-out families; half the planned size |
| P10.10 | Capability baseline and learning curves | **validated** | 45.9 → 55.6 → 58.5 → 69.9 % across 10/25/50/100 % budgets |
| P10.11 | Generalisation G0–G8 | **validated (bounded)** | G0/G1/G8 100 %, G2 50 %, G3 39–44 %, G4 44–56 %, G5 44 % |
| P10.12 | Cross-language transfer | **validated** | EN→PT 54.5 %, PT→EN 56.7 %, bilingual 73.1 / 69.4 % |
| P10.13 | Cross-domain transfer | **validated as abstention** | 0 % closed-set on held-out travel; 83.3 % abstention on the description path |
| P10.14 | Compact verifier retraining | **negative result kept** | 18.7 % verification accuracy, −4.4 pp on choice; weight left at default and ablation published |
| P10.15 | Calibration and open-world | **validated** | ECE 0.060, Brier 0.113; coverage 64.9 % at 91.4 % selective accuracy, 91.7 % abstention on unseen |
| P10.16 | Teacher dependency bounds | **validated (bounds only)** | 15.3 % consultation at threshold 0.3 with 78.0 % ceiling; no external teacher executed |
| P10.17 | Freeze and manifest | **validated** | `models/frozen/v8.6/` with SHA-256 per file and seven gate statuses read from their logs |
| P10.18 | Regression gate | **validated** | fmt 0, clippy 0, 804 passed / 0 failed / 1 ignored across 129 targets with the unconstrained command |

### V8.6 honest scorecard

| Dimension | V8.6 objective | Achieved |
|---|---|---|
| Governance findings corrected | all three, proven live | **yes**, 6/6 live tests |
| Teacher output never authorizes | invariant | **yes**, `action_authorized` false everywhere |
| Dynamic Choice on unseen descriptions | working | **yes**, invariance exact; accuracy 53.7 % EN / 38.1 % PT |
| Dynamic Score on unseen rubrics | ordinal and invariant | **yes** on monotone/invariance; MAE 1.25 / exact 16.7 % |
| Dynamic Noul with four states | four distinct states | **no** for contradiction; 5/12 agreement |
| Bilingual suite | ~1000 per language | **248 per language** ❌ |
| Cross-language transfer | measured | **yes**, 54.5 % / 56.7 % |
| Cross-domain transfer | honest measurement | **yes**, 83.3 % abstention |
| Compact verifier improvement | improvement | **no**, 18.7 %, hurts choice ❌ |
| External teacher | executed | **blocked** ❌ |
| Gates | all green | **yes**, unconstrained 804/0 |
| Freeze | manifest | **yes** |

**V8.6 does not prove that the runtime generalises to natural language.** It proves
that the governance defects are closed on the real transports, that `Choice`,
`Score` and `Noul` can be driven by descriptions and rubrics supplied at request
time with exact invariance and honest abstention, and that generalisation under
disjoint paraphrases is limited by the lexical representation (69.0 % overall,
33–56 % on unseen paraphrases). The Noul contradiction gap and the inert verifier
are the two clearest engineering debts left by this release.

## 14. V8.7 — Intelligence refinement, canonical knowledge architecture and runtime efficiency

Scope: fix the `Noul` contradiction defect, diagnose the inert compact verifier,
improve the shared semantic representation, remove measured duplication from the
dynamic decision paths, expose one coherent knowledge view, and measure release
latency, allocations, memory and footprint with honest reconciliation of the V8.6
numbers.

| ID | Item | Status | Evidence |
|---|---|---|---|
| P11.1 | Evidence reconciliation against raw V8.6 artifacts | **validated** | `v8.7-evidence-reconciliation.json`: 21 matches / 2 protocol differences / 0 mismatches |
| P11.2 | Typed clause-level Noul evidence model | **validated** | `alr-models::noul_evidence`; 11 unit tests; additive `evidence` on REST/MCP |
| P11.3 | `CONFLICTING_EVIDENCE` on genuine conflict | **validated on controlled suite** | 33/33 authored cases, 2 conflicting outputs; exact V8.6 failure now conflicts |
| P11.4 | Compact verifier root cause | **diagnosed** | `v8.7-verifier-diagnosis.json`: legacy AUC 0.609, shared-only 0.767, top-1 16.8 → 45.4 % |
| P11.5 | Verifier fix blended into production | **rejected** | every measured blend lowers Choice (53.7 → 47.8 EN, 38.1 → 37.3 PT); verifier off the production path |
| P11.6 | Dynamic Choice quality | **unchanged** | 53.7 % EN / 38.1 % PT-BR; invariance 40/40 preserved |
| P11.7 | Dynamic Score ordinal quality | **unchanged** | MAE 1.2465, Spearman 0.628; range/direction gaps 0.0 |
| P11.8 | Hot-path allocation removal | **validated** | Choice 7,856 → 1,834 allocs/op (−76.6 %); Score −90.8 % |
| P11.9 | Canonical `KnowledgeCatalog` | **validated** | REST `GET /v1/knowledge/catalog`, MCP `alr.knowledge.catalog`; read-only projection, no third registry |
| P11.10 | Generation-consistent dispatch | **partially validated** | descriptor generation in catalogues; cache epoch keyed by identity+digest+generation; no pre-publication recheck |
| P11.11 | REST/MCP parity for dynamic and cascade | **validated** | e2e 46/46; identical choices, contradictions and catalogue |
| P11.12 | Release profiling with counting allocator | **validated** | Choice 201.3 µs, Noul 12.5 µs, Score 16.4 µs p50; allocations and bytes recorded |
| P11.13 | Release REST/MCP matrix to 500 clients | **validated** | 0 errors, Choice 2,844 rps / p50 10.0 ms at c=500 |
| P11.14 | Idle and loaded memory | **validated** | 6.9 MiB idle, 7.8 MiB loaded, 10.6 MiB peak |
| P11.15 | Binary footprint | **measured, target missed** | minimal 6.697 MiB (V8.5 6.27), semantic 28.212 MiB, CLI 40.026 MiB |
| P11.16 | Index pruning and background compaction | **not attempted** | `v8.7-index-performance.json`, `v8.7-background-compaction.json` state it explicitly |
| P11.17 | Regression gate | **validated** | fmt 0, clippy 0, 815 passed / 0 failed / 1 ignored (release-verified) across 129 targets |
| P11.18 | Freeze and manifest | **validated** | `models/frozen/v8.7/` with SHA-256 per file and gate statuses from the regression evidence |

### V8.7 honest scorecard

| Dimension | V8.7 objective | Achieved |
|---|---|---|
| Noul contradiction | correct four-state behaviour | **yes on 33 authored cases**; not natural language |
| Verifier | improved verification | **diagnosed and repaired offline**, deliberately not shipped |
| Dynamic Choice accuracy | ≥75 % EN / ≥70 % PT | **no**, 53.7 % / 38.1 % |
| Score ordinal quality | Spearman ≥0.80 | **no**, 0.628 |
| Dynamic latency/allocations | measurable reduction | **yes**, −76.6 % allocations, release baseline established |
| One knowledge view | coherent catalogue | **yes**, REST/MCP parity |
| Binary ≤6 MiB | investigate | **no**, 6.70 MiB |
| Idle RSS ≤15 MiB | prefer | **yes**, 6.9 MiB |
| Gates | all green | **yes**, 815/0 |
| Freeze | manifest with digests | **yes** |

**V8.7 does not prove that the runtime reaches the research accuracy targets.** It
proves that the `Noul` contradiction defect is fixed under a typed evidence model,
that the verifier failure had a specific representation cause rather than a
training-budget cause, that the dynamic paths are three to ten times cheaper in
allocations with identical decisions, and that the runtime exposes one consistent
knowledge view over REST and MCP. Accuracy on unseen natural language remains the
central open problem for V8.8.

## 15. V8.8 — Production hardening, operational reliability and sustained performance

Scope: harden the existing runtime rather than add capability. Security regression
across every management path, protocol bounds, teacher SSRF, dependency scanners,
fuzzing, strong generation consistency, persistence and crash recovery, backup and
restore, a sustained-load harness, capacity, resource limits, startup, platform
inventory, deployment templates, a staged soak and an integrated production
demonstration. No new product surface, no commercial features, no V9.

| ID | Item | Status | Evidence |
|---|---|---|---|
| P12.1 | Production-readiness audit and ranked failure modes | **validated** | `docs/reports/v8.8-production-readiness-audit.md`; F1–F12 |
| P12.2 | Threat model and tenancy boundary | **validated** | `v8.8-threat-model.json`; one tenant per process, explicitly not in-process isolation |
| P12.3 | Authorization campaign over every management endpoint | **validated** | 83/83 checks: impersonation, tenant, delegation, provenance, dataset, validation, promotion, rollback, revocation, tampering, replay, stale cache, bounds |
| P12.4 | Input and protocol hardening | **validated** | 17/17 raw-socket probes: 413 over 1 MiB, 400 deep nesting / invalid UTF-8 / truncation, malformed auth, 300 idle sockets, half-open request |
| P12.5 | Teacher and external-network security | **code-verified, not executed externally** | redirects disabled, proxy ignored, 1 MiB reply cap, connect/read timeouts; external teacher disabled by default and never called |
| P12.6 | Dependency scanning | **validated** | cargo-audit 6 → 0; cargo-deny clean; one documented unmaintained exception |
| P12.7 | Fuzzing / mutation campaign | **partial** | 100,000 mutations, 5 parser targets, 0 panics; coverage-guided fuzzing blocked |
| P12.8 | Strong generation consistency | **validated** | 9/9; 0 stale publications in 1,372 concurrent requests; 409 on mismatch; cost within noise (1.11 vs 1.14 ms p50) |
| P12.9 | Background compaction | **deliberately not implemented** | consistency prerequisites unmet; synchronous path preserved; no latency claim |
| P12.10 | Persistence audit and atomic replacement | **validated** | `alr_models::durable::write_atomic`; fsync file + dir on Unix; Windows directory fsync documented as a no-op |
| P12.11 | Failure injection and crash recovery | **validated** | 28/28: 5 SIGKILL cycles, corrupt registry/learning state, missing blob, fail-closed startup |
| P12.12 | Backup and restore | **validated with a negative finding** | restore works; a pre-revocation backup resurrects revoked knowledge unless revocations are replayed |
| P12.13 | Graceful shutdown | **validated** | bounded 10 s grace, readiness drops on signal, clean exit 0.13 s, 5 start/stop cycles |
| P12.14 | Sustained-load harness (closed and open loop) | **validated** | `v8.8-sustained-performance.json`, `v8.8-sustained-repetitions.json`, `v8.8-capacity.json`; server and client instrumentation separated; 20 s warm-up, 3 repetitions per point, 60 s steady-state runs |
| P12.15 | Concurrency matrix 1–500 clients | **validated** | 0 errors, 0 rejects, 0 correctness mismatches; 5.4k–8.2k rps; 6,589–7,710 rps Choice/Noul/Score |
| P12.16 | Sustainable capacity | **measured** | 6,000 rps at 0 rejects, client p99 1.76 ms; 8,000 offered is generator-bound, so no server ceiling is claimed |
| P12.17 | Resource limits | **partially validated** | logical limits enforced; OS-enforced limits not executed; semantic profile unmeasured |
| P12.18 | Startup investigation | **validated** | warm health 524.4 ms vs 2 ms of runtime phases; the gap is process creation, not initialisation |
| P12.19 | Linux / Docker / ARM64 | **blocked** | no Docker daemon, no WSL/Linux host, no macOS; ARM64 compiles (`cargo check`, exit 0) but is never executed |
| P12.20 | Deployment templates | **unverified** | direct binary verified on Windows; Compose, Dockerfile and systemd marked unverified |
| P12.21 | Staged soak | **partial** | Stage A 600.2 s completed, 0 crashes, +2.0 MiB RSS; stages B–D not executed |
| P12.22 | Lightweight diagnostics | **validated** | authenticated `/v1/diagnostics`; fixed cardinality, no raw inputs, bounded latency buckets |
| P12.23 | Integrated production demonstration | **validated** | 17/17 steps on the release runtime, including REST/MCP parity |
| P12.24 | Regression gate | **validated** | fmt 0, clippy 0, **823 passed / 0 failed / 1 ignored across 129 targets**, three release builds, ignored latency test in release |
| P12.25 | Freeze and evidence manifest | **validated** | `data/audit/v8/v8.8-evidence-manifest.json`, `models/frozen/v8.8/MANIFEST.json` |

### V8.8 honest scorecard

| Dimension | V8.8 objective | Achieved |
|---|---|---|
| Management-path authorization | every path verified individually | **yes**, 83/83 |
| Protocol bounds | malformed input never destabilises | **yes**, 17/17 raw probes |
| Dependency security | scanners executed, no hidden exceptions | **yes**, 6 → 0; chrono exception disclosed |
| Fuzzing | coverage-guided campaign | **no**, deterministic mutation only |
| Revocation during serving | no stale publication in strong mode | **yes**, 0 / 1,372 |
| Compaction | concurrent, correct | **no**, deliberately not implemented |
| Persistence | atomic and durable | **yes on Unix semantics**; Windows directory fsync is a no-op |
| Crash recovery | last valid state or fail closed | **yes**, 28/28 |
| Backup restore | must not resurrect revoked knowledge | **no by construction**; procedure requires revocation replay |
| Sustained load | ≥60 s steady, 3 reps | **yes**: 3 reps per point and 3 × 60 s steady state (6.7–7.3 k rps, p99 21–23 ms) |
| Sustainable capacity | server-bound overload behaviour | **partial**: 6,000 rps clean, server never saturated |
| Soak | 10 min minimum | **yes**, 600.2 s |
| Longer soaks | 1 h / 6 h / 24 h | **no** |
| Linux / Docker / ARM64 execution | actual execution | **no**, blocked |
| Intelligence targets | unchanged research limits | **preserved and not claimed** |
| Gates | all green | **yes**, 823/0/1 |
| Freeze | manifest with digests | **yes** |

**V8.8 does not declare ALR fully production-ready.** It proves that the tested
Windows runtime survives malformed input, unauthorized management attempts,
corruption, SIGKILL, revocation during serving and a ten-minute mixed workload,
and that it sustains 6,000 rps of local choice inference without errors. It does
not prove container deployment, Linux execution, multi-hour stability or that a
naive backup restore is safe. Those remain the blocking gates for V8.9
qualification.

The full analysis is in `docs/reports/v8.8-production-hardening-final-report.md`.

---

## 16. V8.9 — Final qualification, independent scientific preparation, recovery integrity & release gates

Scope: resolve critical correctness defects found in V8.8 (`F9` backup resurrection, missing writer exclusion, strong-consistency commit window), eliminate upstream Rust `1.100.0` clippy warning & discovered parser/revocation defects, complete V8 frozen evaluator support without reading `final_test`/`sealed_final`, measure S5 local ONNX + saturation capacity + active-learning 10m soak + Win32 Job Objects, and seal one single-hash release candidate manifest (`models/frozen/v8.9/MANIFEST.json`).

| ID | Item | Status | Evidence |
|---|---|---|---|
| P13.1 | Anti-resurrection restore & external revocation authority (§4–5) | **validated** | `16/16` restore integrity (`v8.9-restore-integrity.json`), external `ALR_REVOCATION_AUTHORITY_DIR`, digest blacklist (`409`), fail-closed `503`/`423` quarantine, admin reconcile; plus fixed `KnowledgeService::revoke` generation contamination on restart |
| P13.2 | OS-backed single-writer directory exclusion (§6) | **validated (local NTFS)** | `8/8` (`v8.9-writer-exclusion.json`) across `data`/`artifacts`/`learning`, aliases, NTFS junction, split dirs, killed writer + stale PID cleanup; network FS untested |
| P13.3 | Linearizable generation consistency & freshness (§7–8) | **validated** | `10/10` forced concurrency boundaries + `2,353` live HTTP reqs (`3` forced `409` conflicts, `0` stale post-ack, `/v1/artifacts/freshness`, `action_authorized=false`, `v8.9-generation-linearizability.json`) |
| P13.4 | V8.8 reconciliation & tracker cleanup (§3, §9–11) | **validated** | Reconciled mixed V8.8 binary SHAs, stale `P0.5`/`P3.11`/`P5.1–P5.5`/`P6.1–P6.2`/`P6.4`/`P6.7`/`P8.5`, fixed `1.100.0` clippy failure |
| P13.5 | Frozen candidate inventory & unified `alr final-eval` (§12–18) | **validated (sealed partition unread)** | `9` manifests / `30` entries (`27` evaluable V5–V8.5, `3` V8.6–V8.8 snapshots explicit `Unsupported`), `7/7` dryruns on `dev_export` clones (`v8.9-evaluator-support.json`), zero `final_test` access |
| P13.6 | Comprehensive authorization & boundary matrix (§19–21) | **validated** | **`202/202` passed** across 16 categories on frozen `alr-serve-minimal.exe` (`v8.9-authorization.json`) |
| P13.7 | Parser hardening & mutation testing (§20) | **partial (libFuzzer blocked)** | Fixed checked allocation bug in `ALRCS1` (`102.67 GB` OOM), `250,000` mutations across `10` targets in `3,176 ms`, `0` panics (`v8.9-fuzzing.json`); `cargo-fuzz`/`clang` absent |
| P13.8 | Dependency security & SBOMs (§20) | **validated** | `0` vulns (`cargo audit`), `cargo deny` clean (`1` chrono exception), `102`/`207`/`249` deps, `335`-pkg CycloneDX + SPDX SBOMs (`v8.9-dependency-security.json`) |
| P13.9 | Runtime profiles `S0–S5` + local ONNX + capacity saturation (§22–23) | **validated** | `7` profiles including live `e5-small-int8` (`388.5 MiB`, `384-dim`) & `e5-small` (`795.6 MiB`); Rust client `72,749.4` RPS peak, `153,798` `429` backpressure, recovery `true` |
| P13.10 | Staged learning-enabled soak (§24–25) | **partial (10m pass; >10m unrun)** | `600.16s` active learning (`37,555` ops, `0` errors, `compile=2`, `promote=2`, `skill_cycles=9`, `280` teacher hits, `1` clean restart, peak RSS `46.62 MiB`); `1h`/`6h`/`24h` not executed |
| P13.11 | OS resource limits, platform boundaries & unlocked compaction (§26–33) | **validated (Windows); Linux/Docker/ARM64 runtime blocked** | Win32 Job Objects (`6` profiles); `IncrementalDomainIndex::compact` unlocked merge (`2–8 µs` p50 readers); ARM64 `cargo check` pass; Linux/Docker/macOS unexecuted |
| P13.12 | 24-step release E2E, full workspace regression & frozen manifest (§34–40) | **validated** | `24/24` E2E (`v8.9-release-e2e.json`), **`832` passed / `0` failed / `1` ignored** (`131` blocks + `24` doctests) + `--release` latency pass, `4/4` binaries & `24/24` evidence SHA-256 verified (`models/frozen/v8.9/MANIFEST.json`) |

All V8.9 qualification reports live under `docs/reports/v8.9-*.md` (recovery/revocation, security, platform verification, production qualification, independent evaluation protocol, qualification audit, and final engineering report).
