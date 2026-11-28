# ALR V6 — Final Engineering & Research Report

**Round:** V6 — Continuous Intelligence, Knowledge Consolidation and Production Certification  
**Positioning:** *Learn once. Decide locally.*  
**Base Git revision:** `ce6038369e27eb8d5bb5e2a4f144ba2addf6bf86`  
**Frozen V5 baseline snapshot (`scripts/snapshot_id.sh`):** `ce6038369e27-8a694ae915030716510c97cf`  
**Toolchain:** `rustc 1.98.1 (48a229cea 2026-09-01)`  
**Hardware:** `x86_64`, Windows (`20` logical CPUs; host 13th Gen Intel Core i7-13650HX 14C/20T, 63.7 GB RAM)

---

## 1. Executive Summary

V6 transitions ALR from offline single-skill prototypes in V5 into a compressed, memory-bounded, drift-aware, ONNX-optional local decision runtime with measured multi-run guarantees and verified live client integrations.

Every reported claim below cites serialized JSON audit artifacts produced locally in [data/audit/v6/](../../data/audit/v6/) or executed regression test suites. Real `final_test` / `sealed_final` partitions remain deliberately untouched for maintainer single-shot verification via `alr final-eval`.

### Key V5 -> V6 Measured Trajectory

| Dimension | V5 Baseline | V6 Verified Outcome | Source Artifact |
|---|---|---|---|
| **Near-topic 7-skill FAR (Banking77)** | `24.36%` | **`3.01%`** (`81.3%` cov) / **`5.37%`** (`85.8%` cov), `0.0%` unrelated OOS | [v6-open-world.json](../../data/audit/v6/v6-open-world.json) |
| **CLINC150 OOS FAR** | `20.0%`–`26.0%` | **`10.0%`** (`91.0%` cov, `94.0%` sel acc); **`6.0%` @ 90% ID TPR** (`bg_energy_gap`, `0.967` AUROC); **`0.0%`** in adaptive cascade | [v6-open-world.json](../../data/audit/v6/v6-open-world.json) · [v6-adaptive-runtime.json](../../data/audit/v6/v6-adaptive-runtime.json) |
| **Low-shot distillation** | Failed (10-shot neg transfer) | **Recovered across `1..50` shots x 3 seeds**: CLINC `0/18` negative runs (`+7.31%` 1-shot, `+8.82%` 5-shot); B77 `+3.99%` 3-shot, `+5.47%` 10-shot | [v6-low-shot-distillation.json](../../data/audit/v6/v6-low-shot-distillation.json) |
| **Continuous 150-intent learning** | Static single-shot only | **`79.2%` acc / `92.1%` cov** (`82.0%` B0 ret, `62 µs p50`); shadow gating cuts oracle calls **`-26.9%`** | [v6-continuous-learning.json](../../data/audit/v6/v6-continuous-learning.json) |
| **Artifact footprint & load time** | `26.3 MB` B77 / `97.9 MB` CLINC JSON | **`7.10 MB`** (`-73%`, `90.52%`, **10x load**) / **`12.86 MB` `int8`** (`-87%`, `93.13%`, **23.3x load**) | [v6-knowledge-compression.json](../../data/audit/v6/v6-knowledge-compression.json) |
| **Multi-skill 7-head p50 latency** | `216 µs` (`528 µs` earlier path) | **`36 µs p50` (`21,367 req/s`)** via column-CSR `IndexedSharedSkillBank` (`6.0x` speedup) | [v6-performance-certification.json](../../data/audit/v6/v6-performance-certification.json) |
| **ASSIN 2 ordinal `Score` (`5` levels)** | Binary classification (`87.8%`) | **`MAE 0.385, Spearman 0.807, Exact 74.2%, Tol+/-1 96.0%`** (vs rubric `-0.054 rho`) | [v6-score-ordinal.json](../../data/audit/v6/v6-score-ordinal.json) |
| **Structured deterministic `Noul`** | Heuristic text matching | **`18/18` (`100%`)** Kleene AST predicates + `4/4` ungrounded abstentions (`0` false accepts) | [v6-noul-deterministic.json](../../data/audit/v6/v6-noul-deterministic.json) |
| **Workspace test suite & lints** | `639 passed, 1 ignored` (V5) | **`657 passed, 0 failed, 1 ignored`**, zero warnings under `clippy --all-targets --all-features -- -D warnings` | Local test run + [v6-security-certification](../../tests/v6_security_certification_tests.rs) |
| **Minimal ONNX-free deliverable** | Checked crate only | **`23.39 MB`** `alr.exe` (`0` ONNX deps in `cargo tree`), **391-crate CycloneDX+SPDX SBOM**, live Python/PHP/Laravel/TS/Rust verified | [v6-release-verification.json](../../data/audit/v6/v6-release-verification.json) · [v6-polyglot-verification.json](../../data/audit/v6/v6-polyglot-verification.json) |

---

## 2. Explicit Answers to the 10 V6 Research Questions

### 1. Do V5 quality claims survive isolated final evaluation?
**Not yet confirmed on held-out `final_test`.** By mandatory isolation discipline, V6 reconstructed and cryptographically froze the V5 candidates from development data into [submission-manifest.json](../../models/frozen/v5/submission-manifest.json) (`manifest_sha256: ee73c03116e6da2937149787a4011a204c87de9936888f796ecc3a6270e29238`) without touching `final_test` or `sealed_final`. Meanwhile, the comparability audit ([v5-comparability-audit.json](../../data/audit/v6/v5-comparability-audit.json)) verified V5 validation performance (`90.71%` B77, `94.67%` CLINC closed-world / `96.49%` selective @ `0.65` gate, `87.80%` ASSIN 2), while flagging that V5 persisted metrics without `.artifact.json` weights (so V5 weights were deterministically reconstructed) and that real final-test generalization remains gated on maintainer execution of `alr final-eval`. See [v6-final-evaluation-protocol.md](v6-final-evaluation-protocol.md).

### 2. Can ALR recognize unfamiliar intents reliably?
**Mostly on unrelated and domain-bounded OOS inputs; partially on ambiguous or negated language.** Quantile-calibrated background logit margins and energy gaps reduced 7-skill near-topic FAR **8x** (`24.36% -> 3.01%–5.37%`) with **`0/50`** unrelated OOS accepts on Banking77, lowered CLINC150 OOS FAR to `10.0%` at `91.0%` ID coverage (`6.0%` FPR @ 90% ID TPR with `bg_energy_gap`, `0.968` AUROC with `bg_logit_margin`), and achieved **`0.0%` OOS FAR** across all adaptive runtime runs. However, controlled 10-category testing ([v6-open-world.json](../../data/audit/v6/v6-open-world.json)) revealed legitimate weaknesses on **ambiguous inputs (`40.0%` FAR, `4/10`)**, **negated intent phrasing (`25.0%` FAR, `2/8`)**, and **near-topic lexical pairs (`12.0%`, `6/50`)** — confirming those inputs still require semantic/NLI or teacher escalation. See [v6-open-world-recognition.md](v6-open-world-recognition.md).

### 3. Can it learn useful knowledge from fewer examples?
**Yes, once negative-transfer pseudo-labels are filtered by class-balanced curriculum and sharpened targets.** Across `1, 3, 5, 10, 20, 50` shots x `3` seeds ([v6-low-shot-distillation.json](../../data/audit/v6/v6-low-shot-distillation.json)), unfiltered KD failed consistently with negative transfer on `3/3` seeds (`-4.56%` to `-9.51%`). Switching to `7_hard_negative_curriculum_kd` eliminated negative transfer completely on CLINC150 (`0/18` runs, achieving **`+7.31%`** at 1 shot, **`+8.82%`** at 5 shots, and **`+6.27%`** at 10 shots over supervised sparse) and boosted Banking77 by **`+3.20%`, `+3.99%`, `+1.91%`, `+5.47%`, `+3.58%`**, with zero negative transfer across 3..50 shots except one 5-shot seed. See [v6-continuous-learning.md](v6-continuous-learning.md).

### 4. Can it continuously acquire new knowledge without unacceptable forgetting?
**Yes under balanced replay and sharpened KD, though a single-digit gap remains relative to full cumulative retraining.** Across 5 sequential batches scaling from 30 to 150 intents ([v6-continuous-learning.json](../../data/audit/v6/v6-continuous-learning.json)), naive incremental fine-tuning forgot `93.3%` (`17.9%` final acc). Under bounded replay + sharpened top-3 KD (`7b_knowledge_compiler_kd_sharpened`), Batch-4 accuracy reached **`79.2%`** (`92.1%` coverage, **`82.0%` Batch-0 retention**, `10.0%` forgetting, `62 µs p50`) vs `90.4%` upper-bound full retraining; strict unsharpened KD initially collapsed coverage to `56.5%` (`55.5%` acc) before margin sharpening resolved it. Meanwhile, shadow-gated routing (`6_knowledge_compiler_shadow_gated`) reduced oracle labeling calls by **26.9%** (`10,959` vs `15,000`). Retention within strict total byte budgets (`<= 4 MB`) achieves **`86.5%` forward / `87.4%` reverse** (`5.2% / 4.4%` forgetting) via importance hard replay ([v6-retention-budgets.json](../../data/audit/v6/v6-retention-budgets.json)). See [v6-continuous-learning.md](v6-continuous-learning.md) & [v6-retention-and-drift.md](v6-retention-and-drift.md).

### 5. Can learned artifacts become smaller without significant quality loss?
**Yes — by 73%–87% on disk and 10x–27x in load time, up to a sharp pruning cliff below 35% vocabulary.** In [v6-knowledge-compression.json](../../data/audit/v6/v6-knowledge-compression.json), `ALRCS1` `keep_75pct_f16` shrinks Banking77 from `26.30 MB -> 7.10 MB` (`27.0%`, `90.52%` acc vs `90.71%`, `13.9 ms` vs `139 ms` load) and CLINC150 from `97.88 MB -> 25.64 MB` (`26.2%`, `94.27%` vs `94.67%`). `keep_50pct_i8` further compresses CLINC150 to **`12.86 MB` (`13.1%`) at `93.13%` accuracy (`22.5 ms` load, `110 µs p50`)**, whereas aggressive pruning to 10–25% vocabulary on Banking77 drops sharply to `12.0%–44.0%`. See [v6-knowledge-compression.md](v6-knowledge-compression.md).

### 6. Can validated knowledge be composed safely?
**Yes, with atomic concurrent reads, zero authorization leakage, isolated revocation, and 36 µs dispatch.** Multi-skill composition tests ([v6-knowledge-composition.json](../../data/audit/v6/v6-knowledge-composition.json), [v6-performance-certification.json](../../data/audit/v6/v6-performance-certification.json), [v6_security_certification_tests.rs](../../tests/v6_security_certification_tests.rs)) demonstrate:
- Shared-feature composition lowers near-topic FAR (`11.25% -> 4.58%` in memory / `3.22%` persisted) with `0.0%` CLINC OOS FAR.
- Skill revocation immediately blocks the revoked intent (`revoked_intent_blocked = true`) while sibling accuracy stays at `82.78%` and `action_authorized_violations = 0`.
- `IndexedSharedSkillBank` column-major CSR evaluates 7 active heads in **`36 µs p50` (`21,367 req/s`)** without dropping SHA-256 verification.
- Concurrent readers survive promotion, rollback, `.part` partial crash files, stale calibrators, and `>2 MB` tamper payloads. See [v6-knowledge-compression.md](v6-knowledge-compression.md) & [v6-production-certification.md](v6-production-certification.md).

### 7. Does the adaptive runtime actually avoid expensive inference under realistic requests?
**Yes when repeated traffic exceeds cache capacity or raw thresholds are calibrated; cold uncached traffic still escalates frequently.** Instrumented live CPU ONNX runs ([v6-adaptive-runtime.json](../../data/audit/v6/v6-adaptive-runtime.json)) show `e5-small` alone takes `5.34–5.62 ms p50` (`168–185 req/s`, `1.68 s` cold load), while sparse inference runs in `54–76 µs p50` (`11.3k–14.5k req/s`). In a cold mixed stream gated on raw probabilities (`0.72`/`0.75`), `55.2%–63.3%` of unique queries escalated to ONNX (`4.6–4.7 ms p50`), whereas adding a `33.3%` repeat-traffic cache reduced overall escalation to `36.8%–42.2%`, cutting median latency to **`115–140 µs p50` (`428–433 req/s`)** at `96.7%–100.0%` selective accuracy and `0.0%` OOS FAR. Applying `multiclass_temp` calibration on the gate removes raw softmax underconfidence (`ECE 0.28–0.31 -> 0.010–0.013`). See [v6-adaptive-runtime.md](v6-adaptive-runtime.md).

### 8. What is the true break-even point of learning versus repeated inference?
**Around ~100k queries in total CPU compute (or ~16k queries purely on marginal CPU when supervised), but immediately (`query #1`) for latency and deployment footprint.** Upfront teacher distillation took `237.0 s` CPU on CLINC150 ([v6-teacher-economics.json](../../data/audit/v6/v6-teacher-economics.json)). Pure local sparse serving (`81.7 µs/query`) beats always-running CPU `e5-small` (`5.40 ms/query`) in cumulative CPU time at `~100k` requests (`245.2 s < 540.9 s`) and delivers `16.9x` less CPU by `1M` queries (`318.7 s` vs `5,400 s`). Additionally, avoiding the `932 MB` ONNX download and dropping tail latency from `~8 ms` to `~0.14 ms` pays off immediately when deploying compact edge binaries; converse short-lived tasks under ~`10k` queries do not amortize distillation CPU. See [v6-adaptive-runtime.md](v6-adaptive-runtime.md).

### 9. Can ALR detect degraded knowledge and recover safely?
**Yes — across all 8 drift scenarios with `0` pre-shift false alarms and automatic rollback on bad shadows.** `DriftDetector` ([drift.rs](../../crates/alr-models/src/drift.rs)) detected sudden, gradual, and new-class shifts within **`2–4` steps** (`15` steps for label-meaning flip) and safely promoted recovered shadow candidates (`72%–94%` post-recovery holdout, [v6-drift-self-correction.json](../../data/audit/v6/v6-drift-self-correction.json)). Crucially, in both `4_recurring_shift` (where the new candidate regressed below active `0.940`) and `8_unsafe_shadow_rollback` (`far = 0.400 > 0.150`), ALR **automatically rolled back**, preserving active model safety. See [v6-retention-and-drift.md](v6-retention-and-drift.md).

### 10. Does ALR offer measurable operational value beyond a conventional static classifier?
**Yes.** A static supervised baseline collapses to **`18.7%` accuracy** after 4 domain expansions and suffers `100%` closed-world OOS false acceptance on CLINC150 unless manually re-trained and thresholded. ALR adds: (a) **continuous incremental acquisition (`79.2%` vs `18.7%`)** with `26.9%` fewer oracle labels, (b) **drift detection + non-self-approving rollback**, (c) **`8x` lower near-topic FAR (`3.01%`)**, (d) **`100%` structured predicate exactness (`Noul`) and `0.807 rho` calibrated ordinal scoring (`Score`)**, (e) **isolated hot revocation & `36 µs` 7-head serving**, and (f) a **`23.39 MB` zero-ONNX binary** verified across 5 language SDKs with CycloneDX/SPDX SBOMs. See [v6-flagship-demo.json](../../data/audit/v6/v6-flagship-demo.json).

---

## 3. Flagship Walkthrough Artifact (`Learn once. Decide locally.`)

Executed via `cargo run -p alr-cli --release --example v6_flagship_demo` -> [v6-flagship-demo.json](../../data/audit/v6/v6-flagship-demo.json):
- Cold-start unknown queries abstain (`cold_start_abstained = true`, `action_authorized = false`).
- Feedback trains & compiles sparse student (`11,544 B` raw) -> `SparseInt8` binary (`25,951 B` persisted container with metadata) in **`5.96 ms`**.
- Reloads both persisted skills across restart (`reloaded_skills_count = 2`), executes repeat queries in **`64 µs p50`** with **`0` ONNX calls**, matches `card_fraud_freeze`, and rejects OOD probes (`ood_rejected = true`).

---

## 4. Known Blockers & Honest Scope Disclosures

1. **`final_test` / `sealed_final` unexecuted:** Preserved for maintainer single-shot command in [v6-final-evaluation-protocol.md](v6-final-evaluation-protocol.md).
2. **Cross-platform builds, Docker daemon, `cargo-audit` / `cargo-deny`:** Only Windows `x86_64` built/executed locally; Linux `x86_64` / ARM64 / macOS ARM64 & RustSec advisory scans are configured in CI/release workflows but were not locally run.
3. **Lexical open-world blind spots:** Ambiguous short probes (`40%` FAR) and paraphrased negations (`25%` FAR) still require NLI/teacher escalation.

---

## 5. V6 Report Index

1. [v6-final-evaluation-protocol.md](v6-final-evaluation-protocol.md) — Baseline freeze, isolation boundary & V5 comparability audit
2. [v6-open-world-recognition.md](v6-open-world-recognition.md) — Open-world layered rejection & hierarchical routing
3. [v6-continuous-learning.md](v6-continuous-learning.md) — Low-shot distillation & 5-batch continuous learning
4. [v6-knowledge-compression.md](v6-knowledge-compression.md) — `ALRCS1` compression Pareto curve & composition/revocation
5. [v6-retention-and-drift.md](v6-retention-and-drift.md) — Strict `64 KB..16 MB` memory budgets & 8-scenario drift self-correction
6. [v6-adaptive-runtime.md](v6-adaptive-runtime.md) — Deterministic `Noul`, ordinal `Score`, real E5 ONNX cascade & teacher economics
7. [v6-production-certification.md](v6-production-certification.md) — Disjoint stress calibration, 3-run perf, security tests, Learning Lab V2, live SDKs & SBOM release verification
8. [v6-final-report.md](v6-final-report.md) — Executive synthesis and answers to Q1–Q10 (this document)
