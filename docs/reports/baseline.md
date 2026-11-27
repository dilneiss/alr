# Baseline Report

Date: 2026-11-27  
Revision: `64a3d4f` + audit changes (uncommitted)  
Purpose: record the state before and after the first repair pass. Numbers are measured, not targets.

## 1. Build, lint and tests

| Check | Before | After | Command |
| :--- | :--- | :--- | :--- |
| Tests | 533 passed, **1 failed** | **536 passed, 0 failed, 1 ignored** | `cargo test --workspace --no-fail-fast` |
| Clippy | 0 warnings | **0 warnings** | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| Formatting | not runnable; 61 diffs once rustfmt was installed | **clean** | `cargo fmt --all -- --check` |
| Debug performance test | failed at 55.24 µs | **ignored in debug; release run passes at 4.69 µs** | `cargo test --release ...` |

The only ignored test is the wall-clock benchmark. It is not skipped everywhere: the release build
executes it. The run used for this report printed 4.69 µs per decision and passed the `< 50 µs`
assertion.

Logs: `data/audit/baseline-tests.log`, `data/audit/tests-after.log`,
`data/audit/clippy-final.log`, `data/audit/fmt-check.log`.

## 2. Kit-JEV agreement

The catalog executes 83 decision models, 2,053 typed questions and 1,431 answer-key checks. The
correct comparison must separate a decision from an abstention:

- `Noul = 0.5` is an abstention. It is neither “yes” nor “no”.
- An abstention is not counted as correct.
- Accuracy is reported over decided answers, alongside coverage.

| Metric | Before (reported) | After (deterministic) |
| :--- | ---: | ---: |
| Models executed | 83/83 | **83/83** |
| Runtime failures | 0 | **0** |
| Typed questions | 2,053 | **2,053** |
| Answer-key checks | 1,431 | **1,431** |
| Correct | 702 (49.1%) | **511** |
| Abstained (`Noul = 0.5`) | counted as correct “yes” | **527** |
| Incorrect | not separated | **393** |
| Coverage | not reported | **63.2%** (904 decided) |
| Accuracy on decided | not reported | **56.5%** |
| Raw agreement (abstention = non-match) | 49.1% with a broken rule | **35.7%** |

The old headline was not a stable measurement: repeated runs produced 695, 698 and 702. The
`Choice` engine iterated a `HashMap` and selected the first maximum; equal probabilities therefore
depended on hash order. The engine now uses ordered maps and an explicit name tie-break.

Per primitive, with the corrected semantics:

| Primitive | Checks | Correct | Abstained | Coverage | Accuracy on decided |
| :--- | ---: | ---: | ---: | ---: | ---: |
| `choice` | 724 | 383 | 0 | 100% | **52.9%** |
| `noul` | 615 | 50 | 527 | **14.3%** | 56.8% |
| `score` | 92 | 78 | 0 | 100% | **84.8%** |

Error distribution among the 393 incorrect answers: 329 wrong `choice` classes, 24 `noul` false
positives, 14 `noul` false negatives, 14 out-of-tolerance `score` answers and 12 ambiguous/multi-key
entries. Details: `data/audit/kit-diagnose.json`; reproduction:
`cargo run -p alr-cli --example kit_diagnose`.

## 3. Performance

Measured on the same machine, release build, loopback, no CPU pinning:

| Measurement | Result |
| :--- | ---: |
| Internal rule/Q-table (`benchmark-vlm`, 3 runs) | **2.0 µs p50** (mean 2.1 µs) |
| HTTP 10,000 requests, c=1 | **0.35 ms p50**, 0.50 ms p95, 0.66 ms p99, **2,720.9 req/s** |
| HTTP 10,000 requests, c=50 | **10.03 ms p50**, 15.98 ms p95, 19.62 ms p99, **4,660.7 req/s** |
| API-reported engine time, c=1 / c=50 | **21 / 17 µs p50** |
| Failed HTTP requests | **0 / 20,000** |

Raw results: `data/audit/http-final-c1.json`, `data/audit/http-final-c50.json`. These replace the older
0.52 ms / 10.05 ms figures in the README; the older numbers were from a prior build and are no
longer the current evidence.

The `benchmark-vlm` command no longer calculates a speedup against cloud VLMs. It measures only the
in-process path; no external model was called, so no comparative latency, cost or bandwidth claim
is produced.

## 4. Security and distribution checks

| Check | Result |
| :--- | :--- |
| Default bind | `127.0.0.1`; verified by server log and `/health` on a test port |
| Non-loopback without API key | warning emitted (code path exercised by unit inspection; no external exposure test) |
| Qdrant delete tenant isolation | unit test asserts tenant + IDs filter |
| Qdrant tenant isolation (live) | not tested; daemon/container not running |
| Docker image build | **blocked**: Docker daemon unavailable |
| `cargo audit` / `cargo deny` | **not run**: commands are not installed |
| ARM64/macOS builds | **not run** in this environment |

## 5. Acceptance status

Validated: workspace tests, Clippy, formatting, Kit execution and deterministic metrics, local bind,
HTTP benchmarks, doctor command, release-gated performance test.

Not validated: Docker runtime, live Qdrant, ARM64/macOS, dependency vulnerabilities, semantic
holdout, JEV Cloud parity. These are limitations, not passes.
