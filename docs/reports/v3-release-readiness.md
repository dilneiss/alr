# V3 — Release Readiness

Snapshot `ac76463` + worktree · Date 2026-11-27

## 1. What is actually ready

| Item | Status | Evidence |
| :--- | :--- | :--- |
| `cargo build --release` on Windows x86_64 | ready | `target/release/alr.exe` |
| Health check + `alr doctor` | ready | `GET /health` returned 200 in the benchmark run |
| Loopback-only default binding | ready | runtime log on `127.0.0.1:3105` |
| Bearer auth when `ALR_API_KEY` is set | ready | 16,000 benchmark requests with token, 0 auth failures |
| Deterministic fast path | ready | 2 µs Snake policy, unchanged |
| Versioned calibration artifacts | ready | `models/calibration/{manifest,noul-v1,choice-v1,score-v1}.json` |
| Sealed-holdout guard | ready | `ALR_ALLOW_SEALED` + access log |
| Reproducible evaluation runner | ready | `examples/v3_runner.rs` with run_id / SHA / dataset hash |

## 2. What is not ready

| Item | Status | Blocker |
| :--- | :--- | :--- |
| Pre-built binaries (Windows/Linux/macOS/ARM64) | not implemented | no CI release workflow exists |
| GitHub Actions release pipeline | not implemented | same |
| Docker multiarch image | **blocked** | Docker daemon unavailable on this machine; the image was never built |
| SBOM / provenance / checksums for releases | not implemented | depends on the pipeline |
| `cargo audit` / `cargo deny` | **blocked** | tools not installed, no registry access verified |
| Rate limiting | not implemented | server has none; documented in `security-report.md` |
| TLS termination | not tested | expected to be terminated by a proxy; unverified |
| Request size limits | not verified | not measured this round |
| Docs site (mdBook/VitePress) | not implemented | — |
| Learning Lab UI | not implemented | — |
| SDKs (Python/TS/PHP) | examples only | not packaged or tested this round |
| Sealed-holdout final number | not produced | reserved for the maintainer |

## 3. Reproduce the numbers in this report set

```bash
cargo build --release -p alr-cli
./target/release/examples/v3_runner --freeze-v2
./target/release/examples/v3_runner --verify-v2
./target/release/examples/v3_runner --fit
./target/release/examples/v3_runner --partition dev --out data/audit/v3-dev.json
./target/release/examples/v3_runner --partition validation --out data/audit/v3-validation.json
./target/release/examples/v3_runner --partition historical-holdout --out data/audit/v3-historical-holdout.json
./target/release/examples/bounded_memory --json > data/audit/v3-bounded-memory.json
./target/release/examples/latency_profile --json > data/audit/v3-latency.json
```

HTTP: see `docs/benchmarks.md`; the four runs in `data/audit/v3-http-c*.json` used
3,000–5,000 requests each with 0 failures.

## 4. What a maintainer must do before any public release

1. Run `v3_runner --partition sealed-final` on a machine that never had the
   development tree, with `ALR_ALLOW_SEALED=1`, and record it as the final number.
2. Build the Docker image on a host with a daemon and publish to GHCR **with
   authorization** — not done here.
3. Install and run `cargo audit` and `cargo deny`.
4. Add rate limiting and a request size cap before exposing the server beyond
   loopback.
5. Re-run the README tables from `data/audit/v3-*.json` instead of trusting the
   prose.

Nothing in this repository was published, pushed or released in this round.
