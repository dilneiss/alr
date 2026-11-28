# ALR V7 Report — Bounded Caching, Lock-Free Reads & Concurrent Server Load (P3.2)

- **Artifact source:** `data/audit/v7/v7-concurrency.json`
- **Core implementations:** `VersionedDecisionCache` / `DecisionCacheEpoch` (`crates/alr-models/src/cache_policy.rs`), `ConcurrentSkillRegistry` (`crates/alr-models/src/continuous_learning.rs`), `JevPlaygroundServer`, and `McpServer` (`crates/alr-mcp/src/server.rs`)
- **Binary under live HTTP/MCP test:** `D:\herd\alr\target\release\alr.exe` (`--features onnx`)
- **Command:** `cargo run -p alr-cli --release --features onnx --example v7_p3_perf_and_concurrency -- --only-concurrency`

---

## 1. Multi-Threaded `VersionedDecisionCache` Epoch Invalidation (`16` Threads)

Exercised `max_entries = 512`, `max_bytes = 262,144 B` (`256 KiB`) across 16 concurrent threads executing `19,200` mixed reads/writes while rotating `skill_bank_revision`, `drift_generation`, `calibration_version`, `risk_class`, `revoked_skills`, and `policy_version`, plus verifying `invalidate_tenant(...)`:

| Property Checked | Observed Value | Status |
|---|---:|---|
| Worker threads / total operations | `16` / `19,200` (`19.96 ms`) | Verified |
| Cross-epoch / revocation stale leaks | **`0`** | Pass |
| Tenant isolation after `invalidate_tenant("tenant-0")` | **`true`** (`tenant-1` preserved) | Pass |
| Bounded entries (`entries <= 512`) | `437 <= 512` (`true`) | Pass |
| Bounded RAM bytes (`approx_bytes <= 262,144`) | `181,600 B <= 262,144 B` (`true`) | Pass |
| Final counters | `hits=19,196`, `misses=54`, `evictions=2,517`, `invalidations=75` | Verified |

---

## 2. Lock-Free-Style `ConcurrentSkillRegistry` Readers + Governed Atomic Lifecycle (`16` Readers + Writer)

16 concurrent reader threads executed `registry.evaluate(...)` against `CompiledDomainIndex` while a concurrent writer executed `compile_shadow_student` -> governance promotion (`promote_shadow_checked`) -> rollback (`rollback_atomic`) -> revocation (`revoke_atomic`):

- **Total concurrent reads:** `479,768` (`0` panics, `0` torn states)
- **Reader latency:** `p50 = 4.3 µs`, `p95 = 24.3 µs`, `p99 = 31.2 µs`, `mean = 6.70 µs`, `max = 8,292.1 µs` (`6,396,906.67 aggregate reads/sec`)
- **Governed promotion approved:** `true`
- **Post-revocation immediate block:** `true` (`cancel_transfer` disabled atomically across readers)

---

## 3. Live Child `alr.exe` HTTP REST & MCP Concurrency Load (`c = 1 .. 500`)

Spawned isolated child processes (`alr playground` with `ALR_API_KEY`, `ALR_PLAYGROUND_PASSWORD`, `ALR_MAX_CONCURRENT_REQUESTS=1024`, `rate_limit_rps=0`, `ALR_BIND_HOST=127.0.0.1`, and `alr mcp` with isolated SQLite DB) and drove real HTTP/1.1 requests with `reqwest` across `c = [1, 10, 25, 50, 100, 250, 500]`:

### 3.1 `POST /v1/systemone` (Varied Choice + Noul Multi-Question Payloads)

| Concurrency | Requests (`ok / err`) | Wall Time | `p50` | `p95` | `p99` | Throughput | Server Peak RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|
| `1` | `250 / 0` | `36.93 ms` | `125.7 µs` | `188.1 µs` | `198.3 µs` | `6,768.94 req/s` | `16.29 MiB` (`17,080,320 B`) |
| `10` | `600 / 0` | `22.59 ms` | `265.4 µs` | `514.2 µs` | `1,936.0 µs` | `26,559.01 req/s` | `19.55 MiB` (`20,504,576 B`) |
| `25` | `800 / 0` | `19.53 ms` | `415.6 µs` | `1,277.0 µs` | `2,851.0 µs` | **`40,959.69 req/s`** | `22.93 MiB` (`24,039,424 B`) |
| `50` | `1,000 / 0` | `30.28 ms` | `1,035.1 µs` | `3,883.4 µs` | `5,523.0 µs` | `33,029.24 req/s` | `28.88 MiB` (`30,277,632 B`) |
| `100` | `1,200 / 0` | `37.72 ms` | `2,152.9 µs` | `8,326.4 µs` | `11,773.7 µs` | `31,810.49 req/s` | `38.25 MiB` (`40,108,032 B`) |
| `250` | `1,500 / 0` | `58.65 ms` | `6,026.2 µs` | `23,250.0 µs` | `32,594.3 µs` | `25,577.06 req/s` | `55.40 MiB` (`58,089,472 B`) |
| `500` | `2,000 / 0` | `110.82 ms` | `20,177.9 µs` | `52,011.2 µs` | `65,271.8 µs` | `18,047.54 req/s` | **`84.20 MiB`** (`88,289,280 B`) |

### 3.2 `POST /api/v1/decisions` (Full Canonical Decision + UI/Trace Report)

| Concurrency | Requests (`ok / err`) | Wall Time | `p50` | `p95` | `p99` | Throughput | Server Peak RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|
| `1` | `250 / 0` | `37.91 ms` | `129.8 µs` | `180.9 µs` | `197.0 µs` | `6,594.32 req/s` | `16.29 MiB` (`17,080,320 B`) |
| `10` | `600 / 0` | `21.52 ms` | `284.5 µs` | `475.4 µs` | `573.0 µs` | `27,876.12 req/s` | `19.55 MiB` (`20,504,576 B`) |
| `25` | `800 / 0` | `17.18 ms` | `440.8 µs` | `924.4 µs` | `1,396.8 µs` | `46,559.00 req/s` | `22.93 MiB` (`24,039,424 B`) |
| `50` | `1,000 / 0` | `21.37 ms` | `901.5 µs` | `1,594.2 µs` | `2,145.0 µs` | **`46,785.81 req/s`** | `28.88 MiB` (`30,277,632 B`) |
| `100` | `1,200 / 0` | `29.25 ms` | `2,009.6 µs` | `3,622.3 µs` | `7,181.0 µs` | `41,024.66 req/s` | `38.25 MiB` (`40,108,032 B`) |
| `250` | `1,500 / 0` | `33.83 ms` | `4,450.1 µs` | `9,694.4 µs` | `12,435.8 µs` | `44,339.47 req/s` | `55.40 MiB` (`58,089,472 B`) |
| `500` | `2,000 / 0` | `48.00 ms` | `8,044.0 µs` | `23,395.6 µs` | `27,796.8 µs` | **`41,666.32 req/s`** | **`84.20 MiB`** (`88,289,280 B`) |

### 3.3 `POST /mcp` (`tools/call` -> `alr.decide`, `risk_class=financial`)

| Concurrency | Requests (`ok / err`) | Wall Time | `p50` | `p95` | `p99` | Throughput | MCP Peak RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|
| `1` | `250 / 0` | `43.30 ms` | `144.5 µs` | `211.2 µs` | `241.4 µs` | `5,773.95 req/s` | `14.84 MiB` (`15,556,608 B`) |
| `10` | `600 / 0` | `23.88 ms` | `311.3 µs` | `523.1 µs` | `1,274.7 µs` | `25,124.68 req/s` | `16.69 MiB` (`17,502,208 B`) |
| `25` | `800 / 0` | `22.04 ms` | `467.0 µs` | `1,606.5 µs` | `2,725.5 µs` | **`36,294.68 req/s`** | `18.69 MiB` (`19,595,264 B`) |
| `50` | `1,000 / 0` | `28.17 ms` | `1,028.5 µs` | `3,392.4 µs` | `6,055.3 µs` | `35,503.80 req/s` | `20.37 MiB` (`21,360,640 B`) |
| `100` | `1,200 / 0` | `39.60 ms` | `2,543.3 µs` | `7,302.7 µs` | `9,913.5 µs` | `30,299.97 req/s` | `22.20 MiB` (`23,281,664 B`) |
| `250` | `1,500 / 0` | `67.15 ms` | `5,860.1 µs` | `28,105.0 µs` | `33,282.3 µs` | `22,336.45 req/s` | `29.04 MiB` (`30,445,568 B`) |
| `500` | `2,000 / 0` | `70.47 ms` | `11,309.3 µs` | `28,019.1 µs` | `34,646.8 µs` | **`28,381.35 req/s`** | **`33.40 MiB`** (`35,020,800 B`) |

Summary across all `22,050` live concurrent HTTP/MCP requests up to `c = 500`: **zero failed requests**, zero timeouts, peak RSS bounded at **`84.20 MiB` (`88,289,280 B`)** for `alr playground` and **`33.40 MiB` (`35,020,800 B`)** for `alr mcp`.
