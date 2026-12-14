# Evaluation and limits

## Accuracy is workload-specific

There is no single meaningful “ALR accuracy” number for every use case. Measure the exact task, candidate labels, evidence sources, data distribution, thresholds, and software identities that matter to the deployment.

At minimum, report:

- Exact-match or task-specific answer accuracy against gold labels.
- Coverage: the share of cases the system answered rather than abstained.
- Selective accuracy among answered cases.
- Abstention quality and false-accept rate on missing or out-of-domain cases.
- Citation precision, polarity, and decisive-evidence recall where citations are used.
- Calibration error and confidence reliability.
- Per-class and subgroup results, with confidence intervals where sample sizes permit.
- Latency and resource use separately from correctness.

Always show the denominator and split. Do not use calibration or training data as independent evaluation. Do not equate top-1 candidate ranking with correct final resolution.

## Current recorded evidence

[AGENTS.md](../../AGENTS.md) records the V9.9.3 mission as **IN_PROGRESS / NOT PROMOTED**, with the last frozen qualification dated December 5, 2026. That snapshot reported 23 measured gates: 11 passed and 12 failed, with 9 unmeasured. It also records:

| Historical V9.9.3 measure | Recorded value |
| --- | ---: |
| ALR Decisions answer accuracy | 36.3% |
| Citation polarity | 73.8% |
| Decisive-evidence recall | 65.7% |
| Answers citing no records | 31% |
| Banking77 top-1 ranking | 72.3% |
| Banking77 correct resolution | 46.3% |
| CLINC150 top-1 ranking | 55.3% |
| Unseen-transfer top-1 ranking | 64.6% |

These are historical source-bound measurements transcribed from the repository's agent guidance. They are not independent verification of this wiki's current source snapshot. They show why ranking metrics, correctness, coverage, and citations must be reported separately. A later source change does not inherit a prior qualification.

## Promotion discipline

Before a release claim, evaluate the exact final source and binaries with:

1. A frozen, disjoint evaluation dataset and declared gold labels.
2. Candidate, executable, policy, and dataset hashes.
3. An executable evaluator and raw per-item outputs.
4. A documented threshold contract.
5. Results for every required gate; missing measurements remain unmeasured.
6. Independent review where the gate requires it.
7. A repeatable command and saved report.

A green compile or test suite is engineering evidence, not a semantic accuracy result. Wire compatibility with JEV is not parity of correctness. Compare both systems on the same blinded examples and scoring rules.

## Research reports versus release qualification

The repository contains historical reports for particular source versions and datasets. Treat them as dated evidence. Do not merge figures across versions, change inventories after seeing outcomes, substitute proxy metrics for promotion gates, or present exploratory results as certification.

See [Benchmarks](../benchmarks.md), [Evaluation](../evaluation.md), [Evidence matrix](../evidence-matrix.md), and [reports](../reports/).
