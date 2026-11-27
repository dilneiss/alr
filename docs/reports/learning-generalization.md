# Learning and Generalization

Date: 2026-11-27 · Harness: `crates/alr-cli/examples/learning_benchmark.rs`
Raw: `data/audit/learning-benchmark.json`

## 1. What this benchmark is, and is not

The ALR Learning Benchmark exists because the Kit-JEV catalog cannot answer the
project's central question — *does the runtime acquire reusable knowledge?* The
Kit is a compatibility reference and its questions were used during development.

The dataset here is **synthetic and template-based**: 5 support intents in pt-BR,
15 training formulations, 15 held-out formulations, 6 training entities and 6
held-out entities per intent (90 training examples, 90 holdout examples, 51
distinct features). The teacher is a **simulation** that returns the expected
label; it is not a language model.

Therefore: the benchmark demonstrates **mechanism**, not language understanding,
not production accuracy, and not anything about real customer traffic. Every
number below is a property of this dataset.

## 2. Learning curve (Experiment A)

Prototype learner (`alr_models::learner`), TF-IDF-free binary features with a
5-character prefix feature for tokens ≥ 6 characters, hybrid cosine + coverage
similarity, abstention below 0.22.

Evaluated on the holdout: **unseen entities and unseen formulations**.

| Examples per intent | Total examples | Coverage | Accuracy on decided | Raw accuracy |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0 | 0.0% | — | 0.0% |
| 1 | 5 | 53.3% | 75.0% | 40.0% |
| 3 | 15 | 60.0% | 66.7% | 40.0% |
| 5 | 25 | 60.0% | 66.7% | 40.0% |
| 10 | 50 | 86.7% | 84.6% | 73.3% |
| 25 | 125 | 86.7% | **100%** | 86.7% |
| 50 | 250 | 86.7% | **100%** | 86.7% |

Reading the curve honestly:

- One example per intent already yields a usable but unstable classifier (75% of
  what it decides is right, on 53% of inputs). It is **not** enough to claim the
  concept was learned.
- Between 1 and 5 examples per intent nothing improves. The features are binary,
  so extra paraphrases of the same template add little.
- The jump happens at 10 and saturates at 25. For these five intents, ~5
  formulations per intent is what turns the mechanism on.
- Coverage stops at 86.7% even with 50 examples: 12 holdout texts are never
  matched, which is the honest ceiling of exact-token overlap on unseen wording.

The earlier prototype with raw IDF weighting and no prefix feature was measured
and rejected during development: on the same probes it abstained on legitimate
paraphrases (similarity 0.16–0.24) and scored 0.36 on an unrelated “change my
address” sentence. The current settings were chosen from that measured separation,
then measured again on the benchmark — not tuned per test sentence.

## 3. Generalization (Experiment B)

Trained once on all 90 training examples.

| Test condition | Coverage | Accuracy on decided |
| :--- | ---: | ---: |
| Seen entities, **unseen wording** | 100% | **100%** |
| **Unseen entities**, seen wording | 100% | **100%** |
| **Unseen entities and unseen wording** | 86.7% | **100%** |

Entity generalization is complete because entity tokens are rare and the prefix
feature collapses them; formulation generalization is complete *among the cases
the learner accepts*. The 13.3% it refuses are the honest failures, and they are
abstentions rather than wrong answers — which is the desired failure mode.

## 4. Out-of-distribution behaviour

8 unrelated inputs (weather, recipes, chess, guitar, translation). The learner
abstained on **8/8 (100%)**. That is a small sample and only shows the threshold
separates two well-separated clusters; it is not evidence of robust OOD detection.

## 5. Teacher economy (Experiment F)

| Scenario | Requests | Teacher calls | Served locally | Reduction |
| :--- | ---: | ---: | ---: | ---: |
| No local knowledge, **simulated** teacher | 90 | 90 | 0 | 0% |
| One validated skill (`cancelamento`) | 90 | 78 | 12 | 13.3% |
| Skills per intent: 2 of 5 validated | 90 | 66 | 24 | **26.7%** |

Two of five intents reached the validation gate. The other three passed 18/18
held-out positives but only 36/72 negatives: a billing skill claimed refund and
cancellation texts because they share `pedido`, `valor`, `cobrança`. The gate
rejected them — which is the gate working, and also the current limit of a
single-prototype-per-intent design.

The end-to-end accuracy with the mix of local answers and simulated teacher
answers was 100%, but that number is almost meaningless: the teacher is perfect
by construction. The informative numbers are the reduction (26.7%) and the
rejection rate (3 of 5).

## 6. Reproduce

```bash
cargo run --release -p alr-cli --example learning_benchmark
cargo run --release -p alr-cli --example learning_benchmark -- --json > data/audit/learning-benchmark.json
cargo test -p alr-models --lib learner
```
