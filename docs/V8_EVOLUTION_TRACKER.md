# ALR V8 — Evolution Tracker

**Mission:** *Learn once. Decide locally.*
**Audit baseline:** `72aeaf9fdc783e4de5079fa46bb5699bf07a186f` (`main`), worktree snapshot `72aeaf9fdc78-447935f3512b0219b430bb50`
**Toolchain:** `rustc 1.98.1`, Windows `x86_64`, 20 logical CPUs
**Evidence root:** `data/audit/v8/` · **Reports:** `docs/reports/v8-*.md`

Status vocabulary (§54): `validated` · `partial` · `negative` · `blocked` · `rejected` · `pending` · `in_progress` · `deferred_by_maintainer`.

> **Read this first.** V8 in this session implemented and measured **one** track end-to-end (Track C, massive knowledge scaling) plus the P0 evidence reconciliation. Every other track is listed as `pending` or `blocked` with the concrete reason. Nothing below is marked `validated` without an artifact under `data/audit/v8/`.

---

## 1. P0 — Establish truth

| ID | Task | Status | Evidence / reason |
|---|---|---|---|
| P0.1 | Audit repository state (HEAD, 23 crates, production paths) | validated | `git rev-parse HEAD` = `72aeaf9f…`; `crates/` contains 23 workspace members; `CompiledDomainIndex` is reachable from `continuous_learning::ConcurrentSkillRegistry` and the CLI learning lab |
| P0.2 | Reproduce V7 baselines | partial | Verified: continual learning 88.55%/1.93%/2.39pp/48.11%, cache 0.7 µs, JEV 40.9 µs p50, compression accuracies, soak 332,533 req/0 err, Docker ELF 17.13 MiB. **Not reproduced:** SystemOne 8.67 µs mean (artifact says 51.52 µs mean, 40.7 µs p50) |
| P0.3 | Evidence reconciliation (12 findings) | validated | [docs/reports/v8-evidence-reconciliation.md](reports/v8-evidence-reconciliation.md), [data/audit/v8/v8-evidence-reconciliation.json](../data/audit/v8/v8-evidence-reconciliation.json) |
| P0.4 | Freeze V7 artifacts into `models/frozen/v7/` | blocked | No trained V7 classifier weights, calibration bundles, cascade configs or continual checkpoints are stored in the repository — only metrics. Freezing would require reconstructing artifacts, and reconstructed weights are not identical to the originals (explicitly disallowed to claim as such) |
| P0.5 | Evaluator support for every artifact format (ALRCS1/ALRCS2/CompressedSparseV2/CompiledDomainIndex/OW-V3/calibration/cascade/checkpoints/ordinal/predicates) | blocked | Not investigated this session; REC-12 records it as carried forward, not as done |

## 2. P1 — Architectural foundations (headless runtime)

| ID | Task | Status | Evidence / reason |
|---|---|---|---|
| P1.1 | Headless serving binary (`alr-serve`) separated from `alr-cli` | pending | Not started. `alr-cli` remains a monolithic 11,413-line `main.rs` that links browser/games/trading/perception/playground |
| P1.2 | Runtime profiles `headless-minimal` / `headless-semantic` / `full` | blocked | Depends on P1.1. Existing `--no-default-features` build (V7 `alr-minimal`, 17.13 MiB ELF / 20.03 MiB PE) is the only separation that exists |
| P1.3 | Measured headless footprint (§10 targets) | blocked | No headless binary exists to measure. `alr-minimal` numbers are V7's, not re-measured in V8 |
| P1.4 | Dependency reduction / feature gating of applications | pending | Not started |

## 3. P2 — Knowledge scalability (the one completed track)

| ID | Task | Status | Evidence |
|---|---|---|---|
| P2.1 | Profile the real 1..1,000+ skill execution path, stage by stage | validated | Fanout cost measured separately from evidence bookkeeping: all-shared 1,000 skills = 144.5 µs exhaustive vs 20.7 µs V8 at identical posting work |
| P2.2 | Massive Skill Index V2 (selective-term-first retrieval + exact rerank) | validated | `compiled_store.rs::MassiveProtoIndex`; auto-engages at ≥512 prototype skills |
| P2.3 | Sound bound for skills the shortlist never visited (no inflated margins) | validated | `unseen_pos_bound` = 0.55·Σ qw·max_w + 0.45·Σ qw, applied to `second_conf` |
| P2.4 | Exact vs approximate separation, with parity/recall/FAR/coverage reporting | validated | 4 families × 3–8 tiers; see `v8-massive-index.json` |
| P2.5 | Large-scale matrix 1 → 100,000 skills | validated | 100,000 skills measured on all three synthetic families (2.9 µs / 363.2 µs / 1,954.5 µs) |
| P2.6 | Adversarial / worst-case high-fanout queries | validated | `synthetic_all_shared` (no selective term at all): parity 1.000, 11.6x faster at 100K |
| P2.7 | WAND / MaxScore / block-max posting-level pruning | pending | Not implemented; only skill-level pruning exists |
| P2.8 | Incremental index updates, delta segments, tombstones, compaction (§15) | pending | Not implemented. Any knowledge change requires a full index rebuild; promotion/revocation latency under load is unmeasured |
| P2.9 | Compressed postings / SIMD accumulation / hierarchical domains | pending | Not implemented |
| P2.10 | Research targets for 1K/10K skills | validated | 1,000 skills: 7.5 µs (unique family) / 16.7 µs (shared); 10,000: 2.8 / 72.5 / 186.2 µs — all ≤ 500 µs |
| P2.11 | Quality cost of retrieval on real classes | **negative** | On real Banking77+CLINC150 classes (227 skills) retrieval abstains materially more (coverage 0.532 → 0.396) while candidate recall stays 0.996. Mitigated by raising the engagement threshold to 512, which restores parity 1.000 for banks ≤ 227 |

## 4. P3 — Unified knowledge artifact

| ID | Task | Status | Reason |
|---|---|---|---|
| P3.1 | `ALRKA1`-style unified artifact (classifier + prototypes + background + OvR + calibration + rejection) | pending | Not started |
| P3.2 | Integrated rejection inside compressed artifacts (closes 38–54% standalone OOS FAR) | pending | Unchanged from V7 |
| P3.3 | Compression-aware calibration / joint quantization | pending | Not started |
| P3.4 | Artifact migration, independent section validation, signatures | pending | Not started |

## 5. P4 — Semantic efficiency

| ID | Task | Status | Reason |
|---|---|---|---|
| P4.1 | Component-wise semantic RSS/latency profiling (§19) | pending | Not started; only V7's aggregate 12.01 ms / 1.09 GiB exists |
| P4.2 | INT8 / smaller-model / distilled-encoder evaluation | pending | Not started; no model weights were downloaded or swapped |
| P4.3 | Semantic distillation into sparse intelligence | pending | Not started |
| P4.4 | Candidate-conditioned verification | pending | Not started |

## 6. P5 — Autonomous learning

| ID | Task | Status | Reason |
|---|---|---|---|
| P5.1 | Matched-protocol comparison of 8 learning regimes (§24) | pending | Not started |
| P5.2 | Teacher reliability layer (§25) | pending | Not started |
| P5.3 | Feedback contamination sweep 0–30% (§26) | pending | Not started |
| P5.4 | Knowledge acquisition lifecycle demo with decreasing teacher calls (§27) | pending | Not started |
| P5.5 | Knowledge consolidation / memory-bounded learning (§28) | pending | Not started |

## 7. P6 — Generalization and hot path

| ID | Task | Status | Reason |
|---|---|---|---|
| P6.1 | ≥1,000 EN + ≥1,000 PT-BR diverse semantic suite (§30) | pending | V7's 156-case suite verified but not expanded |
| P6.2 | Cross-domain / cross-language generalization (§31) | pending | Not started |
| P6.3 | Dynamic Choice/Noul/Score with unseen criteria (§32) | pending | Not started |
| P6.4 | Calibration-as-evidence (ECE/Brier/NLL/risk-coverage) (§33) | pending | Not re-measured |
| P6.5 | Hot-path allocation elimination (`Vec<String>`, 139 substring scans, map cloning) (§34) | **partial** | The largest allocation site found in the multi-skill path was removed for large banks (bounded top-8 evidence instead of per-touched-skill `String`+`BTreeMap`): 10x at 100K skills on the work-equivalent all-shared family. Intent extraction / request maps / serialization untouched |
| P6.6 | Compiled structural intelligence (predicate bytecode/DAG) (§35) | pending | Not started |
| P6.7 | End-to-end request-path profile (§36) | pending | Not started |

## 8. P7 — Operational reliability

| ID | Task | Status | Reason |
|---|---|---|---|
| P7.1 | Security review of changed V8 paths | partial | Reviewed by construction: the new path cannot introduce arbitrary execution (no code loading, only integer postings), revoked/inactive skills never enter the index, `action_authorized` untouched, no new I/O or deserialization. Not an independent audit |
| P7.2 | Fuzzing / property tests for new parsers | blocked | No new parser was added (index is built from in-memory `CompiledSkill`s), so there is nothing new to fuzz; `cargo-fuzz` is not installed |
| P7.3 | `cargo audit` / `cargo deny check` | blocked | Tool binaries not installed on the host; not executed. `deny.toml` policy exists |
| P7.4 | Staged soak 10m/1h/6h/24h | pending | Not executed. V7's 12 s run remains a load test |
| P7.5 | Crash / recovery injection (§44) | pending | Not started |
| P7.6 | Docker build + live container verification | blocked | Depends on host Docker/WSL2 state; V7 left the daemon stopped |

## 9. P8 — Final verification

| ID | Task | Status | Reason |
|---|---|---|---|
| P8.1 | Integrated demonstrations A–D (§49) through production paths | pending | Not built |
| P8.2 | Full workspace regression gate | **partial** | `cargo fmt --all --check` clean; `cargo clippy -p alr-models --all-targets -- -D warnings` clean; `cargo test --workspace --no-fail-fast --locked` → **673 passed, 1 failed, 1 ignored across 121 targets**. The single failure is a pre-existing flaky debug-build latency assertion (`phase34…::test_systemone_api_choice_noul_score`, `<1000 µs` threshold, observed 1540/2175 µs then passing twice on re-run), unrelated to V8 changes (SystemOne does not use `CompiledDomainIndex`) |
| P8.3 | V7 vs V8 comparison | partial | Only for the knowledge-index dimension, and only on matched families |
| P8.4 | Freeze V8 candidates | blocked | Depends on P0.4 |
| P8.5 | Independent evaluation handoff | blocked | Depends on P0.5 and P8.4 |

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
| Knowledge scaling at 1,000 skills | ≤ 50 µs | **7.5–16.7 µs** ✅ |
| Knowledge scaling at 10,000 skills | ≤ 500 µs | **2.8–186.2 µs** ✅ |
| 100,000 skills | establish limits | **2.9 µs / 363 µs / 1,955 µs** ✅ measured |
| Decision parity under retrieval | preserved | 1.000 on real, unique-token and worst-case families; 0.73–0.96 on the shared-vocabulary family (abstention only, 0 false accepts) ⚠️ |
| No bypassed safety guard | zero | revocation + negative prototypes enforced and tested ✅ |
| Headless binary footprint | ≤ 12 MiB Win / ≤ 10 MiB Linux | **not attempted** ❌ |
| Semantic p50 / RSS | ≤ 3 ms / ≤ 300 MiB | **not attempted** ❌ |
| Continual learning ≥ 90%, forgetting ≤ 1% | — | **not attempted** ❌ |
| Joint artifact ≤ 5/8 MiB with ≤ 5% FAR | — | **not attempted** ❌ |
| Dockize/ARM64/soak/audit | executed | **blocked** ❌ |

**V8 is not complete.** It is a verified advance on one dimension — knowledge scaling — with the quality cost of retrieval measured rather than asserted, and a documented correction of twelve V7 evidence defects.
