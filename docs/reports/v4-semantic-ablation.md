# V4 Semantic Ablation

Revision: `5e8dc46f2a2b` (HEAD `5e8dc46`) · Snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Engine `alr-semantic-v4` · Dataset `data/kit_jev_100.json`
sha256 `efce977ca9e87d68758a62f3de4dde5f93424c1d6ef46bc6cb308962cfb6043d`
Encoder `intfloat/multilingual-e5-small@614241f622f5` · NLI `MiniLMv2-L6-mnli-xnli@0a71e92a985b`

Status: **validated** (measurements are real model executions) · **rejected** (no semantic
strategy is promoted to the production default).

## 1. Result in one line

On this catalog a real multilingual sentence encoder scores **28.2%** on Choice against the
lexical baseline's **53.0%**, a hybrid gains **+0.8 pt on dev and loses 1.4 pt on
validation**, and NLI reranking collapses to **27.0%**. The semantic layer is real,
deterministic and measured; it does not improve these decisions.

## 2. Candidate recall comes first

A reranker cannot recover an option that never entered the shortlist, so recall of the
lexical ranking was measured before any reranking:

| Recall@1 | Recall@3 | Recall@5 | Recall@10 | Mean rank | n |
|---:|---:|---:|---:|---:|---:|
| 51.10% | 83.70% | 94.61% | 100% | 2.11 | 724 |

Recall@3 = 83.7% is the ceiling a top-3 reranker could reach on this data. It is reported
because the round's first instinct — "rerank the top three" — would have silently discarded
16.3% of the correct answers before the model saw them.

## 3. Choice strategies

`dev` selects; `validation` only checks. 485 dev checks, 70 validation checks, 134
calibration checks.

| Strategy | dev acc | val acc | dev macro-F1 | dev log loss | dev ECE |
|---|---:|---:|---:|---:|---:|
| A lexical (production) | **53.0%** | **54.3%** | 0.460 | 2.057 | 24.5% |
| B semantic, descriptions | 28.2% | 28.6% | 0.198 | 1.532 | 2.5% |
| B2 semantic, name + description | 30.1% | 28.6% | 0.224 | 1.527 | 3.5% |
| C hybrid (w = 0.8, chosen on dev) | 53.8% | 52.9% | 0.478 | 1.249 | 11.5% |
| D NLI rerank of lexical top-3 | 27.0% | 20.0% | 0.143 | 4.959 | 36.2% |

Hybrid weight sweep on dev: `w=0.0 → 28.2%`, `0.3 → 33.2%`, `0.5 → 48.0%`, `0.6 → 52.2%`,
`0.7 → 52.6%`, `0.8 → 53.8%`, `0.9 → 53.6%`, `1.0 → 53.0%`. The optimum sits at the lexical
end, i.e. the semantic term is mostly noise and only survives as a tie-breaker.

### Why the semantic ranking fails here

1. **The option descriptions contain the answer vocabulary.** Kit apps describe each option
   with quoted examples that mirror the test utterances. Exact overlap retrieves them with
   near-ceiling precision, so a smoothed 384-d vector adds nothing but variance.
2. **Short query vs long definition.** Cosine between a ten-word request and a forty-word
   definition is dominated by shared function words; the margin between options is ~0.05.
3. **Class identifiers leak.** Adding the option name raised dev accuracy from 28.2% to
   30.1% — it is a small effect here, but it confirms the score is partly lexical.

Two formulations were tested to attack (2), both rejected: max-similarity over
description segments (`28.0%`) and mean of the top-3 segments (`28.4%`), measured with
`scripts/probe_choice_formulations.py` on dev.

An earlier attempt encoded the whole `state` JSON envelope rather than the message field and
scored 27.2%. `alr_semantic::semantic_query_text` was added to select the message-like leaf
(`texto`, `mensagem`, `message`, …) and is now covered by unit tests; it raised B to 28.2%
and is correct regardless of this result.

### NLI reranking fails for a different reason

`premise = request`, `hypothesis = option description` asks a 6-layer NLI model to accept a
long definitional list as a single proposition. Log loss 4.96 and ECE 36.2% show the
resulting probabilities are badly overconfident on the wrong side.

## 4. Noul

Baseline is the production lexical engine; escalation runs NLI only on lexical abstentions
(p = 0.5 exactly), with the hypothesis template `Este pedido é sobre {core}.` and the
threshold chosen on dev (0.8). Dev n = 416, validation n = 68.

| | coverage | accuracy on decided | yes precision | no precision |
|---|---:|---:|---:|---:|
| dev, lexical | 76.2% | 61.2% | 47.3% | 76.3% |
| dev, + NLI escalation | **86.3%** | 61.8% | 47.3% | 74.2% |
| validation, lexical | 89.7% | 57.4% | 30.0% | 62.7% |
| validation, + NLI escalation | **95.6%** | 56.9% | 36.4% | 61.1% |

NLI buys **coverage** (+10.1 pt dev, +5.9 pt validation) at unchanged accuracy: it converts
abstentions into "no" answers with roughly the same precision as the lexical "no". It does
not raise affirmative precision, which stays at 47.3% — the round's 75% target is **not
met**.

Why: the Noul instruction is a *question about* the request, not a proposition. Three
templates were probed on dev (raw instruction, declarative rewrite, zero-shot
`Este pedido é sobre …`); separation between positives and negatives tops out at
AUC 0.603. The larger reference model made it worse, not better:

| Model | template | AUC | yes precision @0.2 | recall yes |
|---|---|---:|---:|---:|
| MiniLMv2-L6 | zero-shot | 0.603 | 45.1% | 44.0% |
| MiniLMv2-L6 | raw | 0.566 | 29.7% | 9.5% |
| mDeBERTa-v3-base (n=100) | zero-shot | 0.532 | 62.5% | 13.9% |

A 12-layer mDeBERTa was *not* better than the 6-layer MiniLM on this task. The bottleneck is
the formulation and the domain, not model capacity — so paying 1.1 GB and ~10× latency would
buy nothing.

## 5. Decision

`v4_choice` and `v4_noul` remain **experiment binaries**. Production defaults are unchanged:
the deterministic lexical path, calibration artifacts, and abstention behaviour are
identical to `5e8dc46`. The semantic backend is available for callers that want it, behind
an explicit profile, and is reported as available-but-not-promoted.

## 6. Reproduction

```bash
cargo run -p alr-cli --release --example v4_choice -- --out data/audit/v4-choice-eval.json
cargo run -p alr-cli --release --example v4_noul   -- --out data/audit/v4-noul-nli.json
```

Raw artifacts: `data/audit/v4-choice-eval.json`
sha256 `95df4bb98b7bbac2d6214af8fec75fa344145f80d950680ef18a3bfa52087855`;
`data/audit/v4-noul-nli.json`
sha256 `f03c13e58b11c9c3f76aab9f6c6b58a07980defdf77ba8bce28097b759c7086e`.

## 7. Limitations

* Single catalog, synthetic authoring: descriptions are unusually close to the test
  vocabulary. The negative result says "no gain here", not "semantic models are useless".
* No external dataset was evaluated (see `v4-independent-evaluation.md`).
* Choice checks whose answer key is a list (45 of 902) count for accuracy only; log loss,
  Brier and macro-F1 use the 724 checks with a single string key.
* The runners skip `sealed_final` by construction; the current artifacts contain no sealed rows.
* Artifacts no longer carry timing fields, so a rerun reproduces the file byte-for-byte
  (verified for `v4-noul-nli.json`: identical SHA-256 across two runs).
* Temperature used to build probability vectors for B/B2 (1.0 over cosines×10) is a
  reporting choice, not a calibrated artifact; the ECE column for those rows is therefore
  informative, not a claim of calibration.
