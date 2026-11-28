# V4 Learning and Retention

Revision `5e8dc46f2a2b` · Snapshot `5e8dc46f2a2b-f8d4021c22c273ea843324a3`
Artifacts: `data/audit/v4-bounded-memory.json`, support benchmark run of 2026-11-27

Status: **implemented** and **validated** (entity independence) · **partially validated**
(retention, benchmark).

## 1. Entity-independent learning (fixed)

V3 reported that prototype learning followed entity names rather than intent. The cause was
mechanical: features were built from raw tokens, so `Alice` and `Bob` were as informative as
`refund`.

`alr_models::learner::mask_entities` now replaces entity-like spans before features are built:

```text
Alice             -> ent        R$ 1.234,56  -> money
ORD-98721         -> ent        20/10/2026   -> date
1234              -> num        ana@x.com    -> contact
15%               -> pct
```

The rule is structural (capitalisation, digit runs, currency, dates, e-mail/URL, percent), not
a dictionary of expected answers, so it applies unchanged to any domain.

Masking is lossy **on purpose** and is confined to the learning path. `tokenize` still returns
the literal tokens, and a test asserts that `authorized deletion by Alice` and
`unauthorized deletion by Mallory` remain distinguishable — authorization must never be
computed from the masked form.

`crates/alr-models/tests/v4_entity_learning.rs` (7 tests, all passing):

| Test | What it pins |
|---|---|
| `person_names_do_not_decide_the_intent` | Alice/Bob swap → label follows the intent |
| `order_identifiers_do_not_decide_the_intent` | unseen order ids keep the label |
| `product_company_and_city_names_do_not_decide_the_intent` | unseen companies/cities |
| `currency_amounts_and_dates_do_not_decide_the_intent` | unseen amounts/dates |
| `masking_is_visible_and_documented_behaviour` | the mask is inspectable |
| `literal_tokens_remain_available_for_security_decisions` | security path unaffected |
| `masking_does_not_collapse_distinct_intents` | control: cancel vs send stay apart |

## 2. Support benchmark (simulated teacher)

`alr support benchmark --tickets 5000`, 60/20/20 train/validation/holdout:

| Metric | Baseline | Trained | Holdout (20%) |
|---|---:|---:|---:|
| Resolution | 45.0% | 96.5% | **95.8%** |
| Accuracy | 52.0% | 94.0% | **93.4%** |
| LLM dependency | 100.0% | 1.2% | 1.8% |
| Autonomous | 0.0% | 98.8% | 98.2% |
| Escalation | 55.0% | 3.5% | 4.2% |
| Tool failures | 18.0% | 1.0% | 1.1% |

This is a **mechanism test** with a simulated teacher on synthetic tickets. It shows the
loop learns and stops calling the teacher; it says nothing about real-world language.

Limitation: no pre-change artifact of this exact benchmark was preserved in the repository, so
the effect of entity masking on it cannot be isolated as a before/after delta. That is a
missing measurement, not a claimed non-regression.

## 3. Bounded memory

Re-run after the change (`data/audit/v4-bounded-memory.json`; 5 intents, 60 examples, 12 per
domain). Capacity 32 forces eviction (28 evictions), capacity 64 does not.

| Capacity | Policy | Retained accuracy | Average forgetting | Worst domain | Evictions |
|---:|---|---:|---:|---:|---:|
| 32 | FIFO | 58.3% | 0.40 | 0.00 | 28 |
| 32 | LRU | 58.3% | 0.40 | 0.00 | 28 |
| 32 | Reservoir | **81.7%** | 0.17 | 0.50 | 28 |
| 32 | Diversity | 78.3% | 0.18 | 0.17 | 28 |
| 64 | any | 96.7% | 0.02 | 0.83 | 0 |

Two corrections to V3's framing:

* V3 reported reservoir and diversity at "100% retention" because the experiment never hit the
  capacity limit. Under real pressure they lose 1.4–1.8 examples' worth of accuracy — better
  than FIFO/LRU, not free.
* "Zero forgetting" is not a property of any policy; it is a property of not evicting.

The worst-domain column matters more than the average: FIFO/LRU drop a domain to 0.0 while
reservoir keeps it at 0.5. A single collapsed intent is a production incident even when the
mean looks acceptable.

## 4. What was not done

* No multi-seed study, no distribution drift, no memory-bytes accounting beyond artifact sizes.
  The V3 implementation supports it; the evaluation does not yet.
* No learning-curve sweep (0…250 examples) against a static encoder — that comparison needs the
  external dataset of `v4-independent-evaluation.md`.

## 5. Reproduction

```bash
cargo test -p alr-models --test v4_entity_learning
cargo run -p alr-cli --release --example bounded_memory -- --json
cargo run -p alr-cli --release -- support benchmark --tickets 5000
```
