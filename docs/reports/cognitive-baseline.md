# Cognitive Baseline

Date: 2026-11-27
Repository: `dilneiss/alr`, worktree on top of `8044762`
Engine: `JevTypedJudgeEngine::new()` (the preset shortcut is disabled outside `demo()`)

This document freezes what the engine did **before** any semantic change in this
round, so every later number can be compared against a reproducible reference.

## 1. Environment

| Item | Value |
| :--- | :--- |
| OS | Windows 11 Pro 10.0.26300 |
| CPU | 13th Gen Intel Core i7-13650HX, 14C/20T |
| RAM | 63.7 GB |
| Toolchain | Rust 1.100.0, `--release` |
| Catalog | `data/kit_jev_100.json`, SHA-256 `efce977ca9e87d68758a62f3de4dde5f93424c1d6ef46bc6cb308962cfb6043d` |
| Split manifest | `data/splits/kit-jev-v1.json`, integrity `0dd5d4d29618d7e4fe2881186ed7b81ce273194bb367e976552539904dfba4bf` |

## 2. Determinism of the Kit-JEV result

Method: build once, then execute **ten independent processes** of the diagnostic
runner and compare both the aggregate summary and the full mismatch set.

```bash
cargo build --release -p alr-cli --example kit_diagnose
for i in $(seq 1 10); do ./target/release/examples/kit_diagnose.exe > data/audit/determinism/run-$i.json; done
```

| Observation | Result |
| :--- | :--- |
| Distinct `summary` objects across 10 cold processes | **1** |
| Distinct mismatch sets (order-insensitive) | **1** |
| Mismatch count per run | **393 / 393 / … / 393** |
| Distinct raw file hashes | 10 (see below) |

The **decisions were fully deterministic**, but the *artifact bytes* were not:
`answers` and `probabilities` are `HashMap`s, so JSON key order changed between
processes, and the diagnostic emitted mismatches in `HashMap` iteration order.
That made artifacts impossible to hash or diff. It is fixed in this round:
those maps are serialized in sorted key order and the harness iterates sorted
keys. `tests/cognitive_evolution_tests.rs::test_engine_output_is_byte_identical_across_runs`
now guards it.

What was **not** varied, and therefore not proven: different seeds (the engine
has none), different insertion order (covered separately by the Choice order
test), different concurrency levels (the engine is pure; HTTP concurrency was
measured separately), and a different machine architecture.

## 3. Baseline on the frozen split

The split is assigned per **app** by `sha256(app.id)`, so templates and their
near duplicates cannot straddle the boundary, and it was frozen before any
heuristic change.

| Metric | Development (54 apps) | Holdout (29 apps) | All (83 apps) |
| :--- | ---: | ---: | ---: |
| Checks | 967 | 464 | 1,431 |
| Correct | 341 | 170 | 511 |
| Abstained (`Noul` = 0.5) | 352 | 175 | 527 |
| Incorrect | 274 | 119 | 393 |
| Coverage | 63.6% | 62.3% | 63.2% |
| Accuracy on decided | 55.4% | 58.8% | 56.5% |
| Raw agreement | 35.3% | 36.6% | 35.7% |
| ECE (decided) | 21.1% | 14.1% | — |
| AURC (decided) | 0.435 | 0.326 | — |

Per primitive, all checks:

| Primitive | Checks | Correct | Abstained | Coverage | Accuracy on decided |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `choice` | 724 | 383 | 0 | 100% | 52.9% |
| `noul` | 615 | 50 | 527 | 14.3% | 56.8% |
| `score` | 92 | 78 | 0 | 100% | 84.8% |

The dominant limitation was never “the model is slightly wrong”. It was that
`Noul` abstained on **85.7%** of the checks: the engine only decided when a
fixed danger/safe vocabulary happened to fire.

## 4. Reproduce

```bash
cargo run --release -p alr-cli --example kit_eval -- --verify
cargo run --release -p alr-cli --example kit_eval -- --split dev     > data/audit/kit-dev-baseline.json
cargo run --release -p alr-cli --example kit_eval -- --split holdout > data/audit/kit-holdout-baseline.json
```

Raw artifacts: `data/audit/kit-dev-baseline.json`, `data/audit/kit-holdout-baseline.json`,
`data/audit/determinism/run-1..10.json`.
