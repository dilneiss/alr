# V3 — Performance

Snapshot `ac76463` + worktree · engine `alr-semantic-v3` · release build
Raw: `data/audit/v3-latency.json`, `data/audit/v3-http-c{1,10,50,100}.json`
Machine: i7-13650HX, Windows 11, loopback, `cargo build --release`

## 1. HTTP, re-measured this round

The README previously carried HTTP numbers from the pre-change engine. These are
fresh, on the current tree, 0 auth failures, 0 non-200 responses:

| Concurrency | Requests | p50 | p95 | p99 | Throughput |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 3,000 | 0.43 ms | 0.62 ms | 0.86 ms | 2,166 req/s |
| 10 | 3,000 | 2.47 ms | 4.40 ms | 7.04 ms | 3,721 req/s |
| 50 | 5,000 | 11.24 ms | 17.39 ms | 20.78 ms | **4,159 req/s** |
| 100 | 5,000 | 21.50 ms | 37.31 ms | 44.31 ms | 4,154 req/s |

Engine time reported by the API (`latency_micros`, p50): 26 µs at c=1, 20 µs at
c=10, 18 µs at c=50, 17 µs at c=100.

Interpretation:

- Sequential throughput dropped from the previously reported 2,720 req/s to
  2,166 req/s. The engine now extracts predicates and evaluates evidence on `Noul`
  where it used to answer from a fixed vocabulary; that work is visible at c=1.
- Saturated throughput dropped from 4,660 to 4,159 req/s (-10.7%), and latency at
  c=50 rose from 10.03 ms to 11.24 ms. The server is the bottleneck under
  concurrency (engine p50 stays at 18 µs while wall p50 is 11 ms), so this is queueing,
  not inference.
- Throughput plateaus between c=50 and c=100: adding concurrency beyond 50 buys
  nothing on this machine.

## 2. Engine latency by primitive (238 requests, 188 apps)

| Primitive | p50 | p95 | p99 | Mean |
| :--- | ---: | ---: | ---: | ---: |
| `score` | 18 µs | 35 µs | 74 µs | 20.8 µs |
| `noul` | 25 µs | 72 µs | 119 µs | 32.4 µs |
| `choice` | 78 µs | 150 µs | 216 µs | 83.3 µs |
| Whole request (multi-question) | 478 µs | 1,146 µs | 1,950 µs | 521.8 µs |
| Cold start (`Engine::new`) | 219 µs | — | — | — |

## 3. The 2 µs fast path

The ~2 µs figure belongs to the deterministic Snake rule/Q-table policy. It is a
different product surface: no instruction parsing, no criteria, no option ranking.
It is unchanged and it is **not** used as a headline for semantic inference.

Routing guarantee that holds today: `Level 1` (deterministic rules/skills) never
loads a semantic model, because no semantic model exists in the runtime. If one is
added, it must be behind an explicit profile so this table keeps its meaning.

## 4. Cascade economics

No cascade with optional heavy levels was built this round, so there is nothing to
compare. The measured cost of the semantic work that *was* added is the `noul`
regression from ~14 µs (previous engine) to 25 µs p50 — about 11 µs per question
for a coverage jump from 14.3% to 77.9%. That is the only quality/latency trade
recorded here.

## 5. Memory and CPU

Not measured: no heap profiler, no RSS sampling, no CPU counters. The engine loads
no model weights, so the claim "no model memory" holds by construction; the claim
"memory efficient" is not made.
