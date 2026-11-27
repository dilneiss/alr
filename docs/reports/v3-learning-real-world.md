# V3 — Learning on Representative Data

Raw: `data/audit/learning-benchmark.json`, `data/audit/v3-bounded-memory.json`
Code: `crates/alr-models/src/learner.rs`,
`examples/learning_benchmark.rs`, `examples/bounded_memory.rs`

## 1. Status: still synthetic

No licensed public dataset was added in this round. Every learning number in this
repository comes from template-generated pt-BR sentences with a **simulated**
teacher that returns the expected label and is not a language model. That is stated
in the artifact (`"teacher": "simulated"`) and repeated here because it is the
single most important caveat for every claim below.

The reason is practical, not philosophical: adding an unlicensed scrape would
contaminate the licence story of the whole project, and no authorized corpus was
available in this environment. The harness is dataset-agnostic — `LabeledExample`
plus a split is all it needs — so swapping in a real corpus is an import task, not
a rewrite.

## 2. What the synthetic benchmark still establishes

Mechanism, not understanding:

| Examples per intent | Coverage | Accuracy on decided |
| ---: | ---: | ---: |
| 1 | 53.3% | 75.0% |
| 10 | 86.7% | 84.6% |
| 25 | 86.7% | **100%** |
| 50 | 86.7% | 100% |

- Generalization to unseen entities *and* unseen wording: 86.7% coverage, 100% on
  decided.
- Validation gate: 3 of 5 proposed skills were rejected for claiming related
  intents. The gate works; the single-prototype design is the limit.
- Teacher economy with 2 validated skills: 90 → 66 simulated teacher calls
  (−26.7%). A reduction against a *simulated* teacher is a mechanism check, not a
  cost saving.

## 3. The one finding that generalizes beyond the fixtures

Both learning experiments failed the same way when entities were shared across
intents: the prototype classifier followed the **entity token**, not the intent.
In the bounded-memory experiment this showed up as exactly 50% accuracy on every
domain, always the wrong half, until each domain got its own entity. In the
transfer experiment it showed up as 100% recall with 50% false positives.

That is the empirical basis for the rule in `AGENTS.md` and in the skill gate:
**a shared prototype cannot be trusted to authorize a semantically related skill.**
Per-intent positive prototypes, hard negatives and per-intent margins are the
required design; a global similarity threshold is not enough.

## 4. Learning under a memory budget

| Capacity | Policy | Evictions | Retained accuracy | Forgetting |
| ---: | :--- | ---: | ---: | ---: |
| 32 | fifo / lru | 28 | 60% | 40% |
| 32 | reservoir / diversity | 28 | 100% | 0% |
| ≥64 | any | 0 | 100% | 0% |

See `v3-bounded-memory.md`. The absolute numbers are a property of an easy
synthetic dataset; the policy ordering is the result.

## 5. Targets

| Target | Result |
| :--- | :--- |
| Learning demonstrated on representative data | **not met** (synthetic only) |
| Gain on unseen examples | met on synthetic (75% → 100% decided accuracy, 1 → 25 examples) |
| Proven reduction of external calls | met against a simulated teacher only |
| Retention under memory pressure | met (measured with real evictions) |
| Transfer with false-positive control | **not met** (50% FPR) |

## 6. What a real-world evaluation needs

1. A licensed or explicitly authorized corpus per domain (support tickets, sales
   intents, document routing).
2. Human-validated labels for at least the calibration and validation partitions.
3. A teacher that is a real model, or no teacher at all — the simulated one must
   never be presented as evidence of learned intelligence.
4. PII removal before anything is committed to the repository.

None of the four is in place.
