# V3 — Metric Integrity

Snapshot: `ac76463` + this round's worktree · engine `alr-semantic-v3`
Raw: `data/audit/v3-{dev,validation,historical-holdout}.json`,
`data/audit/v3-latency.json`, `data/audit/v3-bounded-memory.json`

## 1. The 1,287 vs 1,291 discrepancy

Both numbers were real; they came from **different engine builds**.

- `1,291 decided / 90.2% coverage` was produced after the shared-criteria fix
  (758 correct, 140 abstained), and is what the README quoted.
- `1,287 decided` was produced before that fix (757 decided, 144 abstained), and
  is what the calibration report quoted.

The defect was not arithmetic, it was process: two runs, one document each, no
identifier tying a number to a build. Every artifact now carries a `run_id`
(SHA-256 over git SHA + dataset hash + partition + calibration method), the git
SHA, the dataset hash, the engine version and the toolchain, so two numbers can
never be compared without knowing whether they describe the same thing.

## 2. Invariants, enforced in code

```text
total     = correct + incorrect + abstained
decided   = correct + incorrect
coverage  = decided / total
selective = correct / decided
raw       = correct / total
```

`SplitEvaluation::check_invariants()` verifies all five plus "sum of per-primitive
totals equals the global total". It is called by the runner on every evaluation and
by `tests/v3_semantic_integrity_tests.rs::evaluation_invariants_hold`. A report that
fails these is now an error, not a paragraph.

## 3. A real bug found while auditing Score

`primitive_metrics` scored Score against `0.0` whenever the answer key was a list
of acceptable values (`expected.as_f64()` returns `None` for an array, and the code
fell back to zero). That inflated MAE and destroyed the ordinal correlation:

| Metric (dev, n=66) | Before the fix | After the fix |
| :--- | ---: | ---: |
| MAE | 1.327 levels | **0.797 levels** |
| RMSE | — | 0.954 |
| Bias (predicted − expected) | — | **+0.438** |
| Spearman | 0.165 | **0.233** |

The "84.8% agreement with MAE 1.33" apparent contradiction was therefore two
problems: a metric bug, and a tolerance rule (±1 level) that counts near misses as
correct. See `v3-score-evaluation.md`.

## 4. The transfer claim, corrected

`retention-and-transfer.md` said "accuracy on decided 100%" for transfer. The
confusion matrix was 18 TP / 18 FP / 18 TN / 0 FN, which is precision 50%,
recall 100%, false-positive rate 50%, and **66.7% correctness over the binary
decision** — the number that matters. The report has been corrected and the
harness now reports precision, recall and FPR explicitly instead of a single
"accuracy on decided" that was really the same as recall.

## 5. Denominators audited

| Population | Checks | Source |
| :--- | ---: | :--- |
| dev (tuning) | 967 | 54 apps |
| calibration (fit) | 260 | 13 apps |
| validation (selection + reporting) | 144 | 8 apps |
| sealed_final (**not evaluated**) | 60 | 8 apps |
| historical_holdout (already consulted) | 464 | 29 apps |

Per-primitive totals sum to the global total by construction, and the invariant
check fails if they do not. Abstentions are counted per primitive
(`noul` 92 on dev, 0 on `choice`/`score`); an abstention is never counted as a
correct answer anywhere in the harness.

## 6. Still manual

- README numbers are still written by hand; nothing fails the build when a doc
  drifts from `data/audit/`. A CI job diffing a generated table against the docs is
  the next step, and is **not implemented**.
- `cargo audit` / `cargo deny` remain unavailable in this environment.
