# ALR V7 Semantic Reliability & Intent Representation Report

**Status:** Validated (`data/audit/v7/v7-semantic-reliability.json`, `v7_p1_intelligence`)
**Language Policy:** English documentation; bilingual English + Portuguese (`en` / `pt`) benchmark inputs (`data/benchmarks/v7_ambiguity_negation.jsonl`).

## 1. Objective & Architectural Fixes

Flat bag-of-words keyword matching collapses under linguistic nuance: command negations (`"Do not cancel my wire transfer"`), negative incident reports (`"My refund is still not showing up"`), contrastive clauses (`"Rather than blocking my card, just verify the fee"`), hypothetical/quoted text, internal contradictions, and epistemic hedging.

V7 introduces a single canonical `extract_intent_representation` pipeline (`crates/alr-models/src/intent_representation.rs`) shared across `JevTypedJudgeEngine`, `SystemOneEngine`, and `inspect_structural_guard` (`crates/alr-models/src/open_world.rs`):

- **Negation scoping (`ActionNegated` vs `OutcomeNegationReport`):** Distinguishes prohibitive commands targeting action verbs (`cancel`, `block`, `delete`, `refund`, `exclua`, `aprove`) from epistemic/failure incident reports (`don't recognise`, `didn't make`, `could not complete`, `ainda não recebi o estorno`).
- **Negative concord & conditional prohibitions:** Prevents `"nunca ... sem aprovacao"` and `"nao ... sem revisao"` (as well as `"nem"`/`"nor"`) from canceling prohibitive polarity via false double-negation detection.
- **Double-negation cancellation:** Detects genuine double negatives outside negative concord (`"I cannot not cancel"`, `"It is not true that I don't want..."`).
- **Contrastive prefix & infix splitting:** Resolves both prefix (`"Rather than X, Y"`, `"Instead of X, Y"`) and infix (`", instead "`, `", but "`, `" mas "`, `" ao inves de "`) contrast clauses so active intent binds strictly to the resolved clause.
- **UI label vs quoted speech disambiguation:** Distinguishes single-token UI status terms (`"pending"`, `"declined"`) from multi-word quoted/reported utterances (`"do not cancel pending transfer"`, `"bloquear cartão"`).
- **Comma-bounded clause phrase matching (`has_same_clause_phrase`):** Prevents false cross-comma matches (`"agora, nao"` vs `"agora nao"`) in `JevTypedJudgeEngine` (`crates/alr-models/src/jev_playground.rs`).

## 2. Benchmark Results (`156` EN + PT-BR Cases)

Measured from `data/audit/v7/v7-semantic-reliability.json`:

| Metric | Value | Notes |
|---|---:|---|
| Suite size | 156 | 80 English (`100.0%`), 76 Portuguese (`100.0%`) |
| Flat keyword baseline accuracy | 42.95% (`0.4295`) | Pre-representation keyword Baseline |
| V7 `IntentRepresentation` Noul accuracy | **100.00%** (`156 / 156`) | Across all 12 categories |
| Contrast clause routing accuracy | **85.71%** (`12 / 14`) | Active clause `Choice` resolution |
| Negated command FAR (`Open-World V3`) | **0.00%** (`0 / 20`) | Target `<= 5%` |
| Ambiguous hedging FAR (`Open-World V3`) | **0.00%** (`0 / 14`) | Target `<= 5%` |

### Category Breakdown (`by_category`, `v7-semantic-reliability.json`)

| Category | Correct / Total | Accuracy |
|---|---:|---:|
| `adversarial_negation_swap` | 3 / 3 | 100.0% |
| `ambiguous_hedging` | 14 / 14 | 100.0% |
| `clear_imperative` | 15 / 15 | 100.0% |
| `conditional_guard` | 8 / 8 | 100.0% |
| `contradictory_evidence` | 14 / 14 | 100.0% |
| `contrast_clause` | 14 / 14 | 100.0% |
| `double_negation` | 12 / 12 | 100.0% |
| `hypothetical` | 14 / 14 | 100.0% |
| `multi_intent` | 8 / 8 | 100.0% |
| `negated_command` | 20 / 20 | 100.0% |
| `outcome_negation_valid` | 20 / 20 | 100.0% |
| `quoted_speech` | 14 / 14 | 100.0% |

## 3. Regression & Isolation Guarantees

- `cargo test -p alr-models --lib`: `78 passed; 0 failed` (includes unit tests in `intent_representation::tests` and `jev_playground::tests`, including `contrato_lupa_oracle_tests` `18/18` preserved).
- Masked vs raw boundary preserved: `mask_entities` is never permitted to authorize actions (`action_authorized` remains `false`).
