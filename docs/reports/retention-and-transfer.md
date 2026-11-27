# Retention and Transfer

Date: 2026-11-27 · Harness: `crates/alr-cli/examples/learning_benchmark.rs`
Raw: `data/audit/learning-benchmark.json` (experiments C, D and E)

## 1. Retention (Experiment C)

Protocol: fit domain A (`cobranca_duplicada` + `reembolso`, 36 examples), evaluate
on A, then incrementally fit domain B (`acesso_conta`, `cancelamento`,
`entrega_atraso`, 54 examples), and evaluate on A again.

| Stage | Accuracy on decided | Coverage |
| :--- | ---: | ---: |
| After learning A | 100% | 100% |
| After learning B | **100%** | 100% |
| Delta | **0.0 pp** | 0.0 pp |

Interpretation, with the caveat that matters: **no forgetting is possible in this
design**, because incremental `fit` rebuilds the prototypes from the full corpus,
so every domain-A example is still present. This measures *consolidation without
capacity limits*, not forgetting under pressure.

A real forgetting test needs a bounded memory (fixed number of prototypes or
examples), an eviction policy and a re-evaluation of A after eviction. That is not
implemented, so no retention claim beyond “adding a domain did not corrupt the
existing one” is made.

## 2. Transfer (Experiment D)

Protocol: train only on `cobranca_duplicada`, then probe whether the learner
recognizes a *related* billing intent it has never seen (`reembolso`) as belonging
to the same family, while not claiming unrelated intents (`acesso_conta`,
`entrega_atraso`). Transfer is measured as a binary relatedness decision, because
a single-class learner cannot name a class it never saw.

| Measurement | Result |
| :--- | ---: |
| Billing-family texts (`reembolso`) | 18 |
| Detected as billing | **18 (recall 100%)** |
| Unrelated texts (`acesso_conta`, `entrega_atraso`) | 36 |
| Wrongly flagged as billing | **18 (false-positive rate 50%)** |
| Precision | **50%** |
| F1 (relatedness) | 0.667 |
| Overall correctness of the binary decision | **66.7%** (36/54) |

The earlier version of this table reported "accuracy on decided 100%", which was
wrong: in a binary relatedness decision the 18 false positives are decided and are
incorrect, so accuracy is 36/54 = 66.7%. The 100% figure was recall. Corrected
2026-11-27 in the same round that added precision/recall/FPR to the harness.

The first version of this experiment was invalid: it trained a single-class
learner and scored it with top-1 label equality against a different label, which
can only produce 0%. It was replaced by the relatedness probe above.

The honest result is **transfer exists and is dangerous**: shared vocabulary
(`pagamento`, `valor`, `pedido`) carries the related intent, and the same overlap
floods unrelated intents. A prototype is not a boundary. This is precisely why the
skill lifecycle requires negatives in validation, and why the three skills in
`learning-generalization.md` §5 were rejected by the gate.

## 3. Correction (Experiment E)

Two proposals for the `cancelamento` intent:

| Proposal | Built from | Positives (held out) | Negatives (held out) | Accepted | Resulting state |
| :--- | :--- | ---: | ---: | :--- | :--- |
| Poisoned | cancellation examples + one refund text labelled `cancelamento` | 3/3 | 2/2 | **no** | `proposed` |
| Clean | cancellation examples only | 3/3 | 2/2 | **yes** | `validated` → `active` |

The clean skill was then activated and fed 12 incorrect outcomes in monitoring:
its state moved to `degraded` and, on revoke, to `revoked` with version bumped to
2. The audit trail keeps every transition (`proposed → experimental → validated →
active → degraded → revoked`).

This demonstrates the property the briefing asks for: **a teacher proposal is not
promoted on trust, and a promoted skill can be invalidated without touching the
rest of the runtime.** It does not demonstrate automatic detection of a subtle
poisoning that still passes the gate; the poisoned example happened to be caught
because it contradicted the negative set.

## 4. Limits

- Synthetic template data, simulated teacher, 5 intents, 90 examples.
- No language transfer: only pt-BR exists, so “train in one language, evaluate in
  another” is untested.
- Retention has no capacity pressure (see §1).
- The learner is a prototype classifier, not a neural model; these numbers say
  nothing about ONNX/embedding strategies.
