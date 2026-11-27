# V3 — Semantic Ablation

Snapshot `ac76463` + worktree · engine `alr-semantic-v3`

## 1. The honest headline

**Embeddings, NLI and rerankers were not evaluated.** No model artifact was
available locally with a verified licence and checksum, and this environment has no
access to a model registry to fetch one. Inventing an ablation table for models
that were never run would be exactly the fabrication the project forbids.

What *was* measured is the cheaper end of the ladder: deterministic evidence
extraction, criteria handling, and probability calibration. Those results are real
and are reported below.

## 2. Ablation table (measured)

| Variant | Dev correct | Dev accuracy on decided | Dev coverage | Val ECE | Status |
| :--- | ---: | ---: | ---: | ---: | :--- |
| Evidence from instruction (pre-round) | 341 | 55.4% | 63.6% | — | replaced |
| Evidence from target + predicate triggers | 507 | 58.2% | 90.1% | 17.7% | kept |
| + shared-criteria-token removal | **511** | 58.4% | 90.5% | 17.7% | **kept** |
| + temperature calibration | 511 | 58.4% | 90.5% | **14.7%** | **kept** |
| Prefix morphology (5 chars) | 475 | — | — | — | **rejected** |
| IDF between Score rubric levels | 511 (dev) | — | — | — | **rejected** (holdout 96.2% → 76.9%) |
| Compact embeddings for Choice | — | — | — | — | **not run** |
| NLI for Noul | — | — | — | — | **not run** |
| Cross-encoder reranker | — | — | — | — | **not run** |

Every row that says "kept" has a raw artifact in `data/audit/` and passes the
invariant checks. Every row that says "not run" is a gap, not a zero.

## 3. Why the missing rows matter

`choice` is 53.0% accurate and produces 206 of the 456 dev errors. The briefing's
central semantic hypothesis — that similarity-based retrieval plus reranking beats
lexical overlap — can only be tested on Choice, and it has not been tested. Until
it is, the honest claim is:

> The engine improved because it reads the question it was already given. It did
> not improve because it understands language better.

## 4. Cost of the changes that were kept

| Change | Runtime cost | Memory cost |
| :--- | :--- | :--- |
| Target-only evidence | none (same pass) | none |
| Predicate trigger extraction | ~+11 µs p50 on `noul` | none |
| Shared-token removal | negligible | none |
| Temperature calibration | one `f64` op per answer (<1 µs) | one artifact ≤2 KB |

No new dependency was added. `alr-models` still compiles with its existing crate
set; the calibration module uses only `serde` and `serde_json`.

## 5. What would unblock the missing experiments

1. A pinned, licence-checked ONNX sentence encoder (multilingual, ≤120 MB,
   checksum recorded) stored under `models/` and loaded only in an opt-in profile.
2. A labelled entailment set for `noul` in en + pt-BR; the Kit has no
   entailment/contradiction labels, so NLI cannot be validated on it.
3. A reranker budget: p95 ≤5 ms and a hard fallback to lexical when the model is
   unavailable.

None of those exist in this repository today. Naming them is the deliverable; the
numbers are not.
