# ALR V9 — Evolution Tracker

**Mission:** *Learn once. Decide locally.*  
**V8.9 Frozen Reference:** `models/frozen/v8.9/MANIFEST.json` (`832` workspace tests across `131` test targets; `alr-serve-minimal.exe` = `7,654,400` B; `alr-serve-semantic.exe` = `30,213,632` B; `alr.exe` = `43,445,760` B)  
**V9.0 Baseline & Development Revision:** Git HEAD `4d1bb10f9091a0f10c72a5471f43b6de28ab8d50`, frozen V9.0 snapshot `4d1bb10f9091-15bc31119f849919b0dc0572`  
**Toolchain:** `rustc 1.98.1` & `+1.100.0`, Windows `x86_64`, 20 logical CPUs  
**Evidence Root:** `data/audit/v9/` · **Frozen Experimental Submissions:** `models/frozen/v9.0/submission-manifest.json`, `models/frozen/v9.1/submission-manifest.json`, `models/frozen/v9.2/submission-manifest.json`  
**Reports:** [v9.0-semantic-architecture-audit.md](reports/v9.0-semantic-architecture-audit.md), [v9.0-semantic-representation-final-report.md](reports/v9.0-semantic-representation-final-report.md), [v9.1-semantic-distillation-audit.md](reports/v9.1-semantic-distillation-audit.md), [v9.1-semantic-distillation-final-report.md](reports/v9.1-semantic-distillation-final-report.md), [v9.2-semantic-choice-audit.md](reports/v9.2-semantic-choice-audit.md), [v9.2-semantic-choice-final-report.md](reports/v9.2-semantic-choice-final-report.md)

Status vocabulary: `validated` · `partial` · `negative` · `blocked` · `rejected` · `pending` · `deferred_to_v9.1`

> **Program Summary (V9.2).** V9.2 upgraded `ALRSR1` (`repr_version = 3`) with five Phase A runtime/calibration invariants (`0` mismatches over `4,760` policy parity checks and `3,652` dev cases), expanded EN/PT-BR morphological stemming and `54,000`-token `e5-small` + NLI supervision (`83.84%` PCA variance, leakage-cleaned ASSIN2 train `1,523/5,498` and cal `622/1,002` + untouched `v9_2_untouched_suite.jsonl` `319` rows), PCA-aligned asymmetric contextual gating, compact Top-K reranking, a disagreement-balanced lexical-semantic router, and factorized `Match x Consistency` applicability + selected-candidate correctness heads. Evaluated under locked single-point calibration (`v9_2_c9_dim96_seed11`, `6.61 MiB` weight RAM, minimal `alr-serve.exe` = `8,168,448 B` zero ONNX, `21.062 MiB` live RSS), V9.2 improves `Banking77` CR from `13.33%` -> **`20.33%`** (`61.00%` Top-1), lifts `CLINC150` CR nearly 5x from `5.33%` -> **`26.33%`** (**`57.00%` Top-1**, `6.00%` OOS FAR), cuts `ASSIN2 mFAR` (`78.33%` -> **`45.83%`**), and boosts `V9.1 EN` Top-1 (`76.15%`), `V9.1 PT` Top-1 (`61.92%`), and untouched `v9.2` CR (`40.26%` EN / `30.00%` PT). Because `ASSIN2 mFAR` (`45.83% > 12%`), `Banking77/CLINC` `45%` CR targets, and `Legacy` V8.6 CR retention (`16.42%` EN / `19.40%` PT despite `62.69%` / `52.99%` Top-1) did not satisfy all §30 criteria simultaneously, V9.2 receives **`REJECTED_RETAIN_PREVIOUS_PRODUCTION`** and is frozen experimentally at [models/frozen/v9.2/submission-manifest.json](../models/frozen/v9.2/submission-manifest.json). Workspace CI passes cleanly (`137` targets, **`852` passed, `0` failed, `1` ignored**, `0` Clippy warnings on `1.98.1` and `+1.100.0`).
>
> **Program Summary (V9.1).** V9.1 upgraded `ALRSR1` (`repr_version = 2`) with pairwise `e5-small` + `minilmv2-l6-mnli` ONNX teacher distillation (`D0..D5`), `39,986`-token balanced EN/PT-BR lexicon seeding, contextual composition gating, adaptive lexical-semantic fusion (`S7`), and a `14`-feature missing-candidate rejection head (`S7_fused_dim64`). On unseen splits, **`S7_fused_dim64`** (`3.22 MiB` weight RAM, **`16.496 MiB`** live minimal RSS, **`0.488 ms`** p50 loopback HTTP) lifts `Banking77 unseen-15` Top-1 from `54.67%` to **`61.67%`** (`61.13%` 5-seed mean, exceeding `e5-small` FP32 `54.33%` and `e5-small-int8` `56.67%`), cuts `Banking77` dropped-gold FAR **`5.3x`** (`48.0%` -> **`9.0%`**, `7.6%` 5-seed mean), lifts `CLINC150` unseen Top-1 from `49.67%` to **`54.33%`** at `2.0%` (`0.4%` 5-seed) natural OOS FAR, and lifts `V9 Ctrl PT-BR` CR from `20.0%` to **`36.36%`** (`57.11%` Top-1 on `v9_1_bilingual_suite` PT-BR). However, under the pre-registered selection rule ([v9.1-semantic-distillation-audit.md](reports/v9.1-semantic-distillation-audit.md)), `S7_fused_dim64` failed Criterion 1 (`legacy_en` CR `36.57%` vs `R0` `53.73%`; `legacy_pt-BR` CR `32.09%` vs `R0` `38.06%`) and did not reach the `70%` ID coverage / `90%` selective accuracy joint target on open-set splits. Therefore **`R0` and the governed V9.0 path remain default (`rejected_retain_r0`)**, while `S7` is frozen strictly as an experimental candidate at [models/frozen/v9.1/submission-manifest.json](../models/frozen/v9.1/submission-manifest.json). Workspace CI passes cleanly (`135` targets, **`845` passed, `0` failed, `1` ignored**, `0` Clippy warnings on `1.98.1` and `+1.100.0`).
>
> **Program Summary (V9.0).** V9.0 delivered a compact, pure-Rust quantized semantic compiler (`ALRSR1`, optional section `13` inside `ALRKA1`) that lifts unseen `Dynamic Choice` Top-1 accuracy from `45.7%` to **`55.2%`** on `Banking77` (up to `55.67%` at `dim=128`, exceeding full `e5-small-int8` ONNX `55.33%`) and from `34.0%` to **`49.8%`** (`51.33%` at `dim=128`) on `CLINC150` unseen domains at **`0.0%`–`4.0%` natural OOS FAR**, while running inside the minimal zero-ONNX `alr-serve.exe` (`7,882,752 B`, **`13.152 MiB`** loaded RSS vs `388.52 MiB` ONNX INT8). Because `R4` still trails the legacy `R0` lexical engine on the literal `v8.6/bilingual_suite.jsonl` and `V9 PT-BR` literal/tight-paraphrase rows, `R0` is retained as the no-artifact default fallback and `R4` activates strictly through governed `ALRKA1` (`Capability::SemanticRepresentation`) promotion.

---

## 1. Track A — V8.9 Foundation & Historical Reconciliation

| ID | Milestone | Status | Measured Evidence |
|---|---|---|---|
| V9.0-A1 | Verify V8.9 frozen candidate & baseline workspace | validated | `target/v89-frozen/` hashes & sizes verified unchanged (`v9.0-baseline.json`); V8.4–V8.9 audit files checksummed |
| V9.0-A2 | Reproduce baseline intelligence & error taxonomy | validated | [data/audit/v9/v9.0-baseline.json](../data/audit/v9/v9.0-baseline.json): `R0` EN `53.73%` (`72/134`), PT `38.06%` (`51/134`), `p50=175.8 us`; identified `verifier_alignment_gate_override_lock` (`6` EN / `17` PT blocked at `dynamic_choice.rs:489`) |
| V9.0-A3 | Measure local ONNX teacher ceilings (`R5`) | validated | [data/audit/v9/v9.0-teacher-quality.json](../data/audit/v9/v9.0-teacher-quality.json): `e5-small-int8` `55.33%` B77 unseen-15, `70.33%` raw (`68.33%` centered) CLINC unseen-30, `54.55%` EN / `45.45%` PT V9 covered; `minilmv2-l6-mnli` `80.20%` (`AUC 0.8884`) ASSIN2 clean val |
| V9.0-A4 | External HTTP LLM teacher verification | blocked | No external credentials / offline host (`external_http_llm_teacher.executed = false`) |

## 2. Track B — Leakage-Controlled Datasets & Descriptions

| ID | Milestone | Status | Measured Evidence |
|---|---|---|---|
| V9.0-B1 | Slug-free natural intent descriptions (`77` Banking77 + `150` CLINC150) | validated | `data/eval/v9/{banking77_descriptions.json, clinc150_descriptions.json}` (`primary` & `paraphrase` pairs per intent) |
| V9.0-B2 | Intent-disjoint & domain-disjoint clean splits + duplicate quarantine | validated | `data/eval/v9/natural_splits.json`, [v9.0-leakage-audit.json](../data/audit/v9/v9.0-leakage-audit.json): Banking77 `47/15/15` intents (`8` cal / `11` val dupes excluded); CLINC150 `6/2/2` disjoint domains (`10` cal / `6` val dupes excluded); ASSIN2 `5498/1002/500` (`10` val pairs excluded) |
| V9.0-B3 | Bilingual controlled `G0–G8 + A` benchmark suite (`EN` + `PT-BR`) | validated | `data/eval/v9/v9_bilingual_suite.jsonl` (`132/32/116`), `0` train-cal/eval folded overlaps, `24/24` strict zero-token-overlap `G3`, `clean_leakage_gate_passed = true`, `sealed_or_final_test_accessed = false` |

## 3. Track C — Compact Semantic Compiler (`ALRSR1`) & Empirical Ablations

| ID | Experiment / Family | Status | Measured 5-Seed / Dev Evidence |
|---|---|---|---|
| V9.0-C1 | Pure-Rust quantized semantic compiler (`ALRSR1` binary container) | validated | `crates/alr-models/src/semantic_compiler.rs`: asymmetric query/candidate projections, L2-anchored word+stem+greedy subword piece composition (`22,000` teacher-initialized lexicon), MaxSim token-level alignment, structural role features, `ALRSR1` SHA-256 & pre-alloc bounds |
| V9.0-C2 | `R1_sparse_role` ablation (`dim=0`) | validated | `b77_u15`: `29.20%` cov (`44.13%` top1); `clinc_u30`: `12.13%` cov (`33.53%` top1, `2.0%` FAR); fails unseen synonym gaps |
| V9.0-C3 | `R2_contrastive_zero_teacher` ablation | partial | Best on `V9 PT-BR` (`36.36%` vs `29.09%` R0) and `V9 EN` (`37.45%`), but collapses on unseen CLINC domains (`24.33%` top1, `3.33%` cov) |
| V9.0-C4 | `R3a_corpus_teacher_distill` ablation | negative | Distilling only training corpus sentences fails to transfer to unseen CLINC (`23.93%` top1) |
| V9.0-C5 | `R3b_static_teacher_lexicon` (1 seed, frozen E5 PCA vocab) | validated | `b77_u15`: **`56.67%` top1** / `36.33%` cov; `clinc_u30`: **`50.00%` top1** / `18.00%` cov at `2.0%` FAR |
| V9.0-C6 | `R3c_full_distilled_and_contrastive` (5 seeds) | validated | `b77_u15`: `39.33%` cov (`55.47%` top1); `clinc_u30`: `22.87%` cov (`49.20%` top1, `3.6%` FAR) |
| V9.0-C7 | **`R4_calibrated_hybrid` (`dim=64`, winning governed candidate)** | **validated** | [v9.0-representation-comparison.json](../data/audit/v9/v9.0-representation-comparison.json): `b77_u15` **`38.27%±0.49%` cov (`55.20%±0.50%` top1)**, `clinc_u30` **`21.07%±0.49%` cov (`49.80%±0.81%` top1)** at **`0.00%` natural FAR**, `ASSIN2 MC` **`96.89%±0.20%`**, `V9 EN` **`36.36%`** (`G3 EN 25.0%`), `2.32 MiB` section / `1.83 MiB` weight RAM, `8.13 s` train |
| V9.0-C8 | Pareto frontier (`dim=32/64/96/128`) & Open-world calibration | validated | [v9.0-resource-pareto.json](../data/audit/v9/v9.0-resource-pareto.json), [v9.0-open-world.json](../data/audit/v9/v9.0-open-world.json): `dim=128` reaches **`55.67%` b77 top1** & **`51.33%` clinc top1** (`4.0%` FAR, `888 us` K=15 / `1.48 ms` K=30, `3.53 MiB` RAM); Top-1 centered 2D Newton Platt (`cal_ece=0.059`, threshold `0.45` gives `0.0%` nat FAR & `5.0%` near-missing FAR) |
| V9.0-C9 | Legacy `v8.6` & `V9 PT-BR` limitations (`R4` vs `R0`/`R2`) | negative (documented) | `R4` trails `R0` on literal `v8.6` (`28.5% EN / 22.8% PT` vs `53.7% / 38.1%`) and trails `R2`/`R0` on `V9 PT-BR` (`22.2%` vs `36.4%` R2 / `29.1%` R0, `G3 PT=0%`); Banking77 dropped-gold near-missing FAR is `49%` at default `0.361` threshold. Deferred to V9.1 cross-lingual calibration; `R0` preserved as fallback default |

## 4. Track D — Runtime Integration, Governance, Freeze & CI Gates

| ID | Milestone | Status | Measured Evidence |
|---|---|---|---|
| V9.0-D1 | `ALRKA1` Section `13` (`SEC_SEMANTIC_REPRESENTATION`) & validation | validated | `crates/alr-models/src/knowledge_artifact.rs`: capability/section lockstep validation, SHA-256 & length verification, zero regression on existing artifacts |
| V9.0-D2 | Canonical serving integration (`alr-serving` REST + MCP + Catalog) | validated | `ArtifactService::evaluate_dynamic_with_consistency`, `AppState::evaluate_dynamic_choice`, `KnowledgeCatalog`: `semantic_alrka1` under active `ALRKA1`, `lexical_r0` fallback when inactive/revoked, `409 Conflict` under strong-mode revocation race, `423 Locked` under quarantine, `action_authorized=false` everywhere |
| V9.0-D3 | Minimal runtime footprint & live release binary E2E | validated | [v9.0-runtime-profiles.json](../data/audit/v9/v9.0-runtime-profiles.json), [v9.0-runtime-integration.json](../data/audit/v9/v9.0-runtime-integration.json): `alr-serve.exe` minimal = **`7,882,752 B`**, `125` pkgs (`links_ort=false`), loaded semantic RSS = **`13.152 MiB`** (`~29.5x` < `388.52 MiB` ONNX INT8), live HTTP `p50=2.069 ms`, REST/MCP parity `true` |
| V9.0-D4 | Final evaluator support (`SemanticChoiceSpec` & `ALRSR1`) & V9.0 Freeze | validated | `models/frozen/v9.0/submission-manifest.json` (`sha256=34034d61...`, `6` preregistered candidates), `alr final-eval --verify-only` passed (`v9.0-final-eval-verify.json`) |
| V9.0-D5 | Workspace tests, formatter, and dual-toolchain clippy | validated | `cargo test --workspace --no-fail-fast --locked`: `133` targets, **`839` passed, `0` failed, `1` ignored** (`v9.0-regression.json`); `cargo fmt --all -- --check` passed; `clippy --workspace --all-targets --all-features --locked -- -D warnings` clean on `1.98.1` and `+1.100.0` |

## 5. Explicitly Tracked Unexecuted / Blocked Gates (Carried Forward)

| Gate | Status | Notes |
|---|---|---|
| Linux native build & execution | not_executed | Host environment is Windows `x86_64` |
| Docker container build & runtime | not_executed | No Docker execution in V9.0 / V9.1 |
| ARM64 / macOS native execution | not_executed | Targets not provisioned locally |
| Multi-hour learning-enabled soak | not_executed | Extended sustained soak remains deferred |
| Coverage-guided fuzzing (`cargo-fuzz`) | not_executed | Deterministic unit/bounds tamper checks run; coverage-guided libFuzzer deferred |
| Independent sealed final evaluation (`sealed_final`) | not_executed | `models/frozen/v9.0/`, `models/frozen/v9.1/`, and `models/frozen/v9.2/` verified read-only (`--verify-only`); `final_test`/`sealed_final` kept unread |
| External HTTP LLM teacher | blocked | Offline environment without external API keys (`blocked_offline_no_credentials`) |

---

## 6. Track E — V9.1 Teacher Distillation, Adaptive Fusion & Cross-Lingual Generalization

| ID | Milestone | Status | Measured Evidence |
|---|---|---|---|
| V9.1-E1 | Bit-for-bit V9.0 reconciliation & threshold-only control (`S1`) | validated | [v9.1-baseline.json](../data/audit/v9/v9.1-baseline.json), [v9.1-evidence-reconciliation.json](../data/audit/v9/v9.1-evidence-reconciliation.json): `all_comparisons_match = true`; `S1` (`tau = 0.492597`) cut B77 mFAR `48% -> 15%` at cost of B77 CR `38% -> 22%` |
| V9.1-E2 | Expanded leakage-controlled EN/PT-BR suite (`v9_1_bilingual_suite`) | validated | [v9.1-leakage-audit.json](../data/audit/v9/v9.1-leakage-audit.json): `2,326` unique rows (`1,163` EN, `1,163` PT-BR; `487`/`175`/`501`), `0` dupes, `0` cross-split family/desc overlap, `clean_leakage_gate_passed = true` |
| V9.1-E3 | Local ONNX teacher observations & distillation ladder `D0..D5` | validated | [v9.1-teacher-eval.json](../data/audit/v9/v9.1-teacher-eval.json), [v9.1-real-teacher-distillation.json](../data/audit/v9/v9.1-real-teacher-distillation.json): `D0` (`41.0%`/`17.3%`) -> `D5` (**`61.7%`** B77 / **`54.3%`** CLINC / **`57.1%`** bi-PT) |
| V9.1-E4 | Multi-seed `S3..S7` representation & fusion evaluation | partial | [v9.1-representation-comparison.json](../data/audit/v9/v9.1-representation-comparison.json), [v9.1-dynamic-choice.json](../data/audit/v9/v9.1-dynamic-choice.json): `S7_fused_dim64` clears B77 (`61.67%`, mFAR `9.0%`), CLINC (`54.33%`, OOS `2.0%`), V9 PT CR (`36.36%`), `40/40` order/ID invariance, `K=150` (`51.25%`) |
| V9.1-E5 | Pre-registered default promotion decision | rejected | Legacy V8.6 `EN 36.57%` (`-17.16 pp`) and `PT-BR 32.09%` (`-5.97 pp`) miss Criterion 1 (`<= -2 pp` below `R0`); `R0`/V9.0 default retained (`rejected_retain_r0`) |
| V9.1-E6 | Intent representation negative concord fix, minimal E2E, V9.1 experimental freeze & CI | validated | [v9.1-runtime-profiles.json](../data/audit/v9/v9.1-runtime-profiles.json), [v9.1-runtime-integration.json](../data/audit/v9/v9.1-runtime-integration.json), [v9.1-regression.json](../data/audit/v9/v9.1-regression.json), [models/frozen/v9.1/submission-manifest.json](../models/frozen/v9.1/submission-manifest.json): minimal `7,975,936` B (`100` pkgs, zero ONNX), `16.496 MiB` loaded RSS, `0.488 ms` HTTP p50, REST/MCP parity, `845` passed / `0` failed / `1` ignored across `135` targets, `0` Clippy warnings on `1.98.1` & `+1.100.0` |

---

## 7. Track F — V9.2 Semantic Choice, Factorized Heads, Reranking & Honest Qualification

| ID | Milestone | Status | Measured Evidence |
|---|---|---|---|
| V9.2-F1 | Exact V9.1 replay, ASSIN2/ceiling diagnosis & Phase A safety invariants | validated | [v9.2-baseline.json](../data/audit/v9/v9.2-baseline.json), [v9.2-ranking-ceiling.json](../data/audit/v9/v9.2-ranking-ceiling.json), [v9.2-confidence-consistency.json](../data/audit/v9/v9.2-confidence-consistency.json), [v9.2-calibration-parity.json](../data/audit/v9/v9.2-calibration-parity.json): `0/3,652` ranking/guard/bounds errors, `0/4,760` policy parity mismatches, identified `81/120` ASSIN2 cal-val overlap and `27` ASSIN2 negation misses |
| V9.2-F2 | Disjoint calibration hygiene & brand-new `v9_2_untouched_suite` (`54k` bilingual teacher) | validated | [v9.2-leakage-audit.json](../data/audit/v9/v9.2-leakage-audit.json): clean ASSIN2 train (`1,523/5,498`), clean cal (`622/1,002`), `319`-row `v9_2_untouched_suite.jsonl` (`0` family / 4-gram overlap), `16,364` E5 dense vectors + `2,182` NLI pairs, `83.84%` balanced PCA variance |
| V9.2-F3 | `Match x Consistency` applicability + correctness heads (`H0..H5`) & Top-K reranker + router (`C0..C9`) | partial | [v9.2-decision-heads.json](../data/audit/v9/v9.2-decision-heads.json), [v9.2-open-world.json](../data/audit/v9/v9.2-open-world.json), [v9.2-reranking.json](../data/audit/v9/v9.2-reranking.json), [v9.2-routing.json](../data/audit/v9/v9.2-routing.json): `C9` (`dim=96`, `seed=11`) raises B77 CR (`13.33% -> 20.33%`, `61.00%` Top-1), CLINC CR (`5.33% -> 26.33%`, `57.00%` Top-1, `6.00%` OOS FAR), V9.1 EN Top-1 (`76.15%`), V9.1 PT Top-1 (`61.92%`), untouched V9.2 CR (`40.26%` EN / `30.00%` PT), `ASSIN2 mFAR` (`78.33% -> 45.83%`); 5-seed B77 CR `21.13% ± 1.34%` |
| V9.2-F4 | Held-out calibration, risk-coverage curve & resource Pareto (`dim=32..128`) | validated | [v9.2-calibration.json](../data/audit/v9/v9.2-calibration.json), [v9.2-resource-pareto.json](../data/audit/v9/v9.2-resource-pareto.json): `heldout_joint_ece = 0.0435`, risk-coverage `58.12% @ 100% -> 79.18% @ 50% -> 82.10% @ 40%`; `V9.2_dim96` = `6.61 MiB` weight RAM (`8.27 MB` `ALRSR1`) |
| V9.2-F5 | Preregistered default promotion gate (`§30`) | rejected | [v9.2-promotion-verdict.json](../data/audit/v9/v9.2-promotion-verdict.json): `REJECTED_RETAIN_PREVIOUS_PRODUCTION` — misses `ASSIN2 mFAR <= 12%` (`45.83%`), `B77/CLINC >= 45%` CR, and `Legacy CR` (`16.42%` EN / `19.40%` PT despite `62.69%` / `52.99%` Top-1); `R0` and governed V9.0/V8.9 paths retained |
| V9.2-F6 | Minimal release binary E2E, V9.2 experimental freeze (`--verify-only`) & dual-toolchain CI | validated | [v9.2-runtime-integration.json](../data/audit/v9/v9.2-runtime-integration.json), [v9.2-final-eval-verify.json](../data/audit/v9/v9.2-final-eval-verify.json), [v9.2-regression.json](../data/audit/v9/v9.2-regression.json), [models/frozen/v9.2/submission-manifest.json](../models/frozen/v9.2/submission-manifest.json): `alr-serve.exe` minimal = `8,168,448` B (`102` crates, zero ONNX), `21.062 MiB` loaded RSS, REST/MCP parity, revocation fallback, `action_authorized = false`; **`852` passed / `0` failed / `1` ignored across `137` targets**, `cargo fmt` passed, `0` Clippy warnings on `1.98.1` & `+1.100.0` |
