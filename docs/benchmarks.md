# Reproducible Benchmarks

This page records what was measured, on which machine, with which commands. It is a reproducibility baseline, not a universal guarantee.

For the short table, see the [README](../README.md#reproducible-benchmarks). The older visual comparison against cloud VLMs in [`benchmark-alr-vs-vlm.md`](benchmark-alr-vs-vlm.md) is illustrative, not a controlled head-to-head.

## Measurement environment

| Item | Value |
| :--- | :--- |
| Date | 2026-11-27 |
| CPU | 13th Gen Intel Core i7-13650HX, 14 cores / 20 logical processors |
| RAM | 63.7 GB |
| OS | Windows 11 Pro 10.0.26300 |
| Rust | `rustc 1.100.0 (0ef1bc386 2026-11-09)` |
| Build | `cargo build --release -p alr-cli` (default release profile) |
| Server | `alr playground --port 3000`, loopback only |
| Client | Node.js v24.21.0, global `fetch` (undici connection pool) |
| Network | localhost loopback; no TLS, proxy or external network |
| Endpoint | `POST /v1/systemone` with the 3 primitives (`noul`, `choice`, `score`) |
| Payload | [`scripts/benchmark_payload.json`](../scripts/benchmark_payload.json) |

No CPU pinning, process priority change or OS tuning was applied. The machine was running the normal desktop workload.

## Results

### HTTP end-to-end, 10,000 requests

| Concurrency | Throughput | p50 | p95 | p99 | Non-2xx |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 2,720.9 req/s | **0.35 ms** | 0.50 ms | 0.66 ms | 0 |
| 50 | 4,660.7 req/s | **10.03 ms** | 15.98 ms | 19.62 ms | 0 |

The concurrency-50 run trades per-request latency for throughput: requests queue behind the shared server process. Both runs completed 10,000 requests with zero failures. Each run was preceded by a 1,000-request warmup at the same concurrency.

### Engine time reported by `latency_micros`

| Concurrency | p50 | p95 | p99 |
| ---: | ---: | ---: | ---: |
| 1 | 21 µs | 30 µs | 41 µs |
| 50 | 17 µs | 33 µs | 47 µs |

`latency_micros` is the in-process typed-decision time reported by ALR. It excludes JSON parsing, HTTP routing, authentication, response serialization and OS scheduling. Do not compare it with an HTTP round-trip.

### Internal decision benchmark

```bash
./target/release/alr benchmark-vlm --iterations 1000
```

Observed: **2.0 µs p50 per local decision** (mean 2.1 µs across 3 runs of 1,000 iterations). The command prints the median in-process latency; its visual comparison against cloud VLMs is illustrative and not a controlled head-to-head benchmark.

### Vector retrieval (mock store)

```bash
./target/release/alr qdrant-benchmark --dimensions 384 --mock
```

| Metric | Observed |
| :--- | ---: |
| Documents | 30 |
| Test queries | 12 |
| Hit@1 | 91.7% |
| Hit@3 | 100% |
| MRR | 0.958 |
| Mean retrieval latency | 130 µs |
| p50 / p95 | 120 µs / 195 µs |
| int8 memory reduction | 75% (1536 → 384 bytes/vector) |

The mock store is deterministic and runs without Docker. Results against a real Qdrant instance depend on collection size, HNSW settings, network and hardware.

## Reproduce the HTTP benchmark

Start an isolated ALR instance. The benchmark token below is local and temporary; do not reuse it.

```bash
ALR_API_KEY=bench-token ALR_PLAYGROUND_PASSWORD=bench-pass \
  ./target/release/alr playground --port 3100

# In another terminal:
node scripts/benchmark_http.mjs \
  --url http://127.0.0.1:3100/v1/systemone \
  --token bench-token \
  --requests 10000 \
  --concurrency 50 \
  --warmup 1000 \
  --json data/http-bench.json
```

The script uses only Node.js built-ins and reports percentiles, throughput, failure count and the engine `latency_micros` distribution.

### Equivalent run with `oha`

Any HTTP load generator can replay the same payload. Example with [`oha`](https://github.com/hatoo/oha):

```bash
oha -n 10000 -c 50 -m POST \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $ALR_API_KEY" \
  --body "$(cat scripts/benchmark_payload.json)" \
  http://127.0.0.1:3000/v1/systemone
```

`wrk` and `hyperfine` are also suitable: `wrk` for HTTP throughput, `hyperfine` for comparing CLI startup or batch commands. Report the tool, version, concurrency and payload with the numbers; otherwise the result is not comparable.

## What these numbers do not prove

- They do **not** measure JEV Cloud. No controlled side-by-side benchmark against JEV was run because that requires JEV credentials and a fixed region/plan.
- They do **not** establish semantic accuracy. Accuracy against the Kit-JEV declared answer key is reported separately in the [compatibility guide](compatibility.md#kit-jev-results).
- They are **not** a capacity plan. A production deployment adds TLS, reverse proxies, tenant data, Qdrant latency and larger payloads.
- They are **not** a latency guarantee for other hardware. Re-run the commands above on the target machine.
