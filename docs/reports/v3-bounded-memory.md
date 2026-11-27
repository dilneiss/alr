# V3 — Bounded Memory and Real Forgetting

Raw: `data/audit/v3-bounded-memory.json`
Code: `alr_models::learner::BoundedExampleStore` · Harness:
`crates/alr-cli/examples/bounded_memory.rs`

## 1. Why the previous retention result was vacuous

The last round reported "retention 1.0 → 1.0, zero forgetting". That was true and
meaningless: incremental `fit` kept every example, so nothing could be forgotten.
A retention test without eviction is not a test of memory.

## 2. What was built

`BoundedExampleStore` enforces a hard capacity and counts real evictions, with four
policies:

- **FIFO** — drop the oldest;
- **LRU** — drop the label consulted least recently (`touch_label` records use);
- **Reservoir** — random replacement with a fixed seed (an approximation of
  reservoir sampling, documented as such);
- **Diversity** — on insert, drop the stored example most similar to the incoming
  one.

The learner is rebuilt from the store after each domain, so an evicted example is
genuinely gone from the prototypes.

## 3. Experiment

Synthetic pt-BR, 5 intents × 12 training + 12 held-out sentences, each intent with
its own entity. Learn A → evaluate; learn B → evaluate A,B; … learn E. Capacity is
the independent variable; the model is otherwise identical.

| Capacity | Policy | Evictions | Retained accuracy | Avg forgetting | Backward transfer | Coverage |
| ---: | :--- | ---: | ---: | ---: | ---: | ---: |
| 32 | fifo | 28 | 60.0% | 40.0% | −40.0% | 61.7% |
| 32 | lru | 28 | 60.0% | 40.0% | −40.0% | 61.7% |
| 32 | reservoir | 28 | **100%** | **0.0%** | 0.0% | 100% |
| 32 | diversity | 28 | **100%** | **0.0%** | 0.0% | 100% |
| 64 / 128 / 4096 | any | 0 | 100% | 0.0% | 0.0% | 100% |

## 4. What this says, and what it does not

- **Eviction policy matters.** At a 32-example budget (60 examples seen), FIFO and
  LRU lose 40% of their accuracy; the two policies that keep a spread of examples
  lose nothing.
- **LRU degenerates to FIFO here** because the only usage signal is "the domain just
  learned", so the oldest untouched domain is always the eviction victim.
- **The 100% ceiling is a property of the dataset**, not of the method: five
  intents with distinct entities are trivially separable by this learner. The
  informative result is the *relative* gap, not the absolute accuracy.
- Capacity 64 already exceeds the 60 examples, so rows above 64 are a no-eviction
  control, not evidence about policies.

## 5. A finding worth keeping: entity dominance

The first version of this experiment reused entities across domains. Every domain
scored exactly 50%, always the wrong half — the learner was following the entity
name, not the intent ("Loja Verde" pointed at cancellation no matter what the
sentence said). The dataset now assigns one entity per domain, which removes the
confound. This is the same failure mode as the transfer experiment's 50%
false-positive rate, and it is the strongest argument against using a single shared
prototype to authorize semantically related skills.

## 6. Limits

- Synthetic data, single language, 5 intents, 12 examples per intent.
- No byte-budget accounting: capacity is in examples, not memory. A byte-based
  budget is not implemented.
- Per-domain and per-tenant quotas are not implemented.
- No replay buffer and no consolidation step; the learner rebuilds from raw stored
  examples, which is O(n) per learning step.
