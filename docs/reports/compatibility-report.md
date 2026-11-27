# Compatibility Report

Date: 2026-11-27

## 1. Scope

This report separates four different claims:

1. **Transport compatibility** — HTTP method, path, authentication and status codes.
2. **Schema compatibility** — request/response fields and types.
3. **Behavioral compatibility** — same inputs produce semantically equivalent answers.
4. **Hosted parity** — agreement with JEV Cloud.

Only 1 and 2 are partially validated locally. 3 is measured only against the bundled Kit-JEV key.
4 was not tested: no authorized JEV Cloud credentials were used.

## 2. `/v1/systemone` checks

| Area | Observation | Status |
| :--- | :--- | :--- |
| Method/path | `POST /v1/systemone` | verified by integration test |
| Authentication | `Authorization: Bearer <ALR_API_KEY>` | verified |
| Input | `state`, `questions` (`type`, `instructions`, `criteria`, `threshold`, `temperature`) | verified by contract tests |
| Primitives | `choice`, `noul`, `score` | verified |
| Output | `choice`, `noul`, `score`, `probabilities`, `confidence`, `latency_micros`, `model` | verified |
| Unknown fields | tolerated by Serde defaults; not exhaustively fuzzed | partial |
| Invalid payloads | rejected with 4xx through Axum/Serde; not exhaustively tested | partial |
| Body size | 4 MB limit on the Playground | verified in code |
| Error shape | JSON error body on handled paths; not guaranteed identical to JEV | partial |
| SDKs | Python/TypeScript examples exist; no official packaged SDK in this pass | not implemented |
| Generic HTTP clients | exercised by Node benchmark and cURL tests | verified |
| JEV Cloud parity | not tested | blocked (credentials) |

## 3. Kit-JEV results

| Check | Result |
| :--- | ---: |
| Apps in catalog | 100 (17 interactive works + 83 models) |
| Models executed | 83 / 83 |
| Runtime failures | 0 |
| Typed questions | 2,053 |
| Answer-key checks | 1,431 |
| Correct | 511 |
| Abstained (`Noul = 0.5`) | 527 |
| Incorrect | 393 |
| Coverage | 63.2% |
| Accuracy on decided | 56.5% |
| Raw agreement | 35.7% |

This is **not** a parity score. It is agreement with the key bundled in the local catalog. Executing
83 models successfully says nothing about semantic equivalence.

## 4. Known incompatibilities

- ALR adds `probabilities`, `confidence`, `legend`, `latency_micros`, `model` and local endpoints;
  strict decoders may reject them.
- `Noul` can return exactly 0.5 to signal abstention. Callers must not coerce it to “yes”.
- `confidence` is clamped/rounded in the local engine and is not calibrated against JEV.
- No official JEV SDK is bundled; only HTTP examples are provided.
- No claim of TypeSafe affiliation, certification or hosted-model parity is made.

## 5. Next work

1. Add JSON-schema contract tests with valid, invalid, unknown and oversized payloads.
2. Package and test thin Python and TypeScript clients against the same contract fixtures.
3. Instrument the exact-preset shortcut and publish whether it fires in each compatibility test.
4. Only after a frozen holdout exists, measure semantic agreement and report it as such.
