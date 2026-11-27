# Performance Evaluation

Date: 2026-11-27  
Build: release, Rust 1.100.0, Windows 11 Pro, i7-13650HX (14C/20T), 63.7 GB RAM. No CPU pinning.

## 1. Results

| Workload | Result | Status |
| :--- | ---: | :--- |
| Internal rule/Q-table, 1,000 iterations, 3 runs | **2.0 µs p50** (mean 2.1 µs) | measured |
| HTTP `/v1/systemone`, 10k requests, c=1 | **0.35 ms p50**, 0.50 ms p95, 0.66 ms p99 | measured |
| HTTP throughput, c=1 | **2,720.9 req/s** | measured |
| HTTP `/v1/systemone`, 10k requests, c=50 | **10.03 ms p50**, 15.98 ms p95, 19.62 ms p99 | measured |
| HTTP throughput, c=50 | **4,660.7 req/s** | measured |
| API `latency_micros`, c=1 / c=50 | **21 / 17 µs p50** | measured |
| Failed requests | **0 / 20,000** | measured |
| Semantic/ONNX decision | not isolated in this run | not tested |
| SQLite retrieval | not isolated in this run | not tested |
| Live Qdrant retrieval | service unavailable | not tested |
| Teacher-assisted decision | requires external credentials | not tested |
| Cold start / idle CPU / RAM | not instrumented | not tested |

Raw JSON: `data/audit/http-final-c1.json`, `data/audit/http-final-c50.json`.  
Commands:

```bash
ALR_API_KEY=bench-token ./target/release/alr playground --port 3000
node scripts/benchmark_http.mjs --url http://127.0.0.1:3000/v1/systemone \
  --token bench-token --requests 10000 --concurrency 1 --warmup 1000
node scripts/benchmark_http.mjs --url http://127.0.0.1:3000/v1/systemone \
  --token bench-token --requests 10000 --concurrency 50 --warmup 1000
./target/release/alr benchmark-vlm --iterations 1000
```

## 2. Comparison with the previously published baseline

| Metric | Previous | Current | Note |
| :--- | ---: | ---: | :--- |
| Internal decision | 2.5 µs | **2.0 µs p50** | same command, new build; 3-run p50 |
| HTTP c=1 p50 | 0.52 ms | **0.35 ms** | same machine class |
| HTTP c=1 throughput | 1,744.8 req/s | **2,720.9 req/s** | improved |
| HTTP c=50 p50 | 10.05 ms | **10.03 ms** | within run-to-run noise; throughput 4,660.7 vs 4,647.4 req/s |
| HTTP failures | 0 | **0** | 20,000 requests |

The current run is not a controlled A/B experiment: it used a different binary and a fresh process.
The c=50 difference is small and should not be presented as a regression or an improvement without
repeated runs.

## 3. What was intentionally not optimized

- No SIMD/AVX2/NEON work was added. There is no profile showing that these paths dominate.
- No cache was introduced for decisions; correctness and tenant isolation take precedence.
- No connection-pool or executor tuning was changed.
- The server remains single-process; c=50 latency is queueing, not a per-request CPU cost.

## 4. Profiling gaps

The following are required before any further optimization claim:

1. Separate benchmarks for rules, Q-table, semantic scoring, ONNX, SQLite and Qdrant.
2. p99.9 and standard deviation, not only p50/p95/p99.
3. CPU, RSS, disk I/O and idle consumption sampled during the run.
4. Cold start and warm start measured separately.
5. A reproducible baseline file keyed by commit SHA and dependency lockfile.

## 5. Honesty note

`benchmark-vlm` no longer compares its in-process measurement to cloud VLM HTTP latency, and it no
longer prints cost, bandwidth or compliance multipliers. Those figures were hard-coded and not
measured. The command now reports only the local measurement and states that no external service was
called.
