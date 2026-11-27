# Error Analysis

Date: 2026-11-27 · Source: `data/audit/kit-all-final.json` (1,431 checks, all apps)
Method: `cargo run --release -p alr-cli --example kit_eval -- --split all`

The harness records one row per check with the expected value, the predicted
value, the confidence, the probabilities and a heuristic failure category. The
category is **descriptive, not authoritative**: a wrong answer can have several
plausible causes and only the first matching bucket is kept. It exists to
prioritize work, not to explain individual cases.

## 1. Distribution

| Category | Count | Share of 1,431 |
| :--- | ---: | ---: |
| `choice_wrong_class` | 299 | 20.9% |
| `abstention_insufficient_evidence` | 140 | 9.8% |
| `noul_false_positive` | 58 | 4.1% |
| `noul_negation_false_positive` | 53 | 3.7% |
| `noul_false_negative` | 52 | 3.6% |
| `choice_fallback_selected` | 27 | 1.9% |
| `noul_negation_miss` | 22 | 1.5% |
| `score_numeric_reasoning` | 10 | 0.7% |
| `choice_ambiguous_key` | 8 | 0.6% |
| `score_out_of_tolerance` | 4 | 0.3% |

`noul_negation_false_positive` means the state contains a negator and the answer
was an incorrect “yes”. It is a *sub-case* of the false-positive bucket, split
out because negation is the most actionable semantic signal.

## 2. The asymmetry that matters

| Decision | Count | Accuracy |
| :--- | ---: | ---: |
| `Noul` answered **yes** (`p ≥ 0.5`) | 212 | **47.6%** |
| `Noul` answered **no** (`p < 0.5`) | 263 | **71.9%** |

The engine is a conservative *rejector* and a weak *acceptor*. Saying “no” is
reliable because it follows from a specific predicate being absent from a short
state. Saying “yes” inherits every lexical trap in the corpus: a shared subject
noun, a quoted example, a negated predicate, or a question whose predicate is a
synonym of the state's word.

This is why the release notes do not claim a precision improvement. Coverage
went from 63.2% to 90.2%; accuracy on decided went from 56.5% to 58.7%. The gain
is in answered volume and correct-answer count (511 → 758), not in sharpness.

## 3. Worst categories

| Category | Checks | Raw agreement | Coverage |
| :--- | ---: | ---: | ---: |
| `casa-jogos` | 15 | 40.0% | 100% |
| `atendimento` | 131 | 42.0% | 98.5% |
| `confianca` | 119 | 42.0% | 89.1% |
| `dados` | 131 | 44.3% | 84.0% |
| `imediata` | 111 | 46.8% | 77.5% |
| `construtores` | 121 | 47.9% | 88.4% |
| `educacao` | 162 | 49.4% | 80.2% |

Best: `juridico` 84.3% on 51 checks, `radares` 74.2% on 186, `vendas` 53.0% on
394. `juridico` is small; it must not be generalized into “ALR is reliable for
legal decisions”.

## 4. Representative failures (anonymized to the case shape)

1. **Shared subject noun.** Question: “A resposta diz que a planta usa a luz do
   Sol para fazer a fotossíntese?” State: “É quando a planta fabrica a própria
   comida.” The token `planta` is the *subject*, not the predicate. A specificity
   gate (longer tokens weigh more, a single short token cannot sustain “yes”)
   removed part of this class, at the cost of abstaining more.
2. **Quoted counterexample.** Question: “O prompt explica o negócio com
   detalhes? Só dizer \"minha loja\" não conta.” The term `loja` came from the
   counterexample and matched the state. Fixed by stripping quoted spans and
   clause markers (`não conta`, `não vale`) before extracting predicates.
3. **Negated predicate.** State: “não cancela a fatura”. A negation window of
   three tokens before the predicate now flips it to negative evidence instead of
   affirmative.
4. **Choice lexical overlap.** `parcial → completa`, `todos → feminino`,
   `negativar → manter`: the option descriptions share most of their vocabulary
   with the state, so description overlap alone cannot separate them. The IDF
   weighting between options helped only marginally (+7 checks across dev+holdout).
5. **Ordinal ambiguity.** `score_numeric_reasoning` cases require reading numbers
   out of the text (“multa de 100%”, “2% ao mês”); the current rubric matcher
   ignores numeric magnitude.

## 5. What was deliberately not done

- No per-app rules, no answer-key lookup, no identifier-specific branches.
- No threshold raised to suppress the weak classes just to make the average look
  better: the abstention rate is reported next to every accuracy number.
- No tuning on the holdout. Every change was measured on `dev`; failures found on
  the single holdout read are recorded as reversions, not as new tuning rounds.

## 6. Next highest-value work

1. Predicate-centered extraction (verb phrase, not unigram) to raise the 47.6%
   “yes” precision without dropping coverage.
2. Calibration of the `Noul` probability, which is currently overconfident
   (see `calibration-report.md`).
3. Synonyms/embeddings for `Choice` descriptions, evaluated on `dev` and then
   once on the frozen holdout.
