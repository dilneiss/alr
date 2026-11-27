# Evolution Tracker

Last updated: 2026-11-27  
Revision: `64a3d4f` + uncommitted audit changes

Status vocabulary: **validated** (implemented and checked), **partial**, **not implemented**,
**not tested**, **blocked**, **hypothesis**.

| Phase | Priority | Work | Dependency | Status | Evidence |
| :--- | :--- | :--- | :--- | :--- | :--- |
| 0 | P0 | Baseline: tests, Clippy, fmt, Kit, HTTP | — | **validated** | `docs/reports/baseline.md` |
| 1 | P0 | Initial audit and severity map | baseline | **validated** | `docs/audit/initial-audit.md` |
| 2 | P0 | Qdrant tenant-safe delete | — | **validated** | unit test + `qdrant.rs` |
| 3 | P0 | Loopback bind for Playground/MCP | — | **validated** | runtime log, `/health` |
| 4 | P0 | Deterministic Choice tie-break | — | **validated** | two-run regression test |
| 5 | P0 | Abstention-aware Kit metrics + coverage | phase 4 | **validated** | `kit-diagnose.json`, tests |
| 6 | P0 | Remove fabricated VLM/compliance claims from CLI and test output | — | **validated** | `run_benchmark_vlm`, latency test |
| 7 | P0 | Release-gated wall-clock performance test | — | **validated** | 4.69 µs release |
| 8 | P1 | Freeze semantic development/holdout split | dataset design | **not implemented** | — |
| 9 | P1 | Remove preset memorization from default JEV engine | — | **validated** | `demo()` only; regression test |
| 10 | P1 | Improve `Noul` coverage with generic evidence extraction | phase 8 | **hypothesis** | `semantic-evolution.md` |
| 11 | P1 | Calibration: Brier, ECE, log loss, abstention curve | phase 8 | **not implemented** | — |
| 12 | P1 | Learning proof: teacher calls before/after on unseen data | phase 8, teacher | **not implemented** | `learning-evaluation.md` |
| 13 | P1 | Dependency scanning (`cargo audit`/`deny`) and secret scan | tooling | **not run** | — |
| 14 | P1 | HTTP rate limiting and resource limits | design | **not implemented** | `security-report.md` |
| 15 | P1 | Docker build, non-root run, health, volume restore | Docker daemon | **blocked** | daemon unavailable |
| 16 | P1 | Multiarch release workflow, checksums, SBOM, provenance | CI design | **not implemented** | `distribution-report.md` |
| 17 | P1 | CI matrix (Linux/Windows/macOS, x86_64/ARM64) | runners | **partial** (Linux + ARM64 check only) | `.github/workflows/ci.yml` |
| 18 | P1 | `alr doctor` onboarding diagnostic | — | **validated** | command output |
| 19 | P2 | Playground UX audit (dashboard, Decision/Learning/Benchmark labs) | API metrics | **not implemented** | — |
| 20 | P2 | SDKs (Python/TypeScript/PHP/Rust) and contract fixtures | schema freeze | **partial** (examples only) | `compatibility-report.md` |
| 21 | P2 | Docs site (mdBook/VitePress) and link validation | docs | **not implemented** | — |
| 22 | P2 | Launch kit and channel-specific posts | validated claims | **not implemented** | — |
| 23 | P2 | Observability: Prometheus/OpenTelemetry, per-tenant metrics | runtime work | **partial** (basic metrics/logs exist) | — |
| 24 | P3 | Commercial extension architecture (Cloud/Studio/Hub) | stable core | **not implemented** | — |

## Immediate next actions

1. Run the final `fmt`, `clippy` and workspace tests after the last CLI edit.
2. Instrument the exact-preset path and freeze a Kit holdout before changing semantic heuristics.
3. Install and run `cargo audit`/`cargo deny`; add the result to the security report.
4. Start Docker Desktop and verify build, non-root execution, `/health`, and volume restore.
5. Add a proxy-level rate limit and document TLS termination.

## Rules for updating this file

- Do not mark a phase validated without a command output or artifact path.
- Do not mark blocked work as failed or passed; say **blocked** and name the dependency.
- Do not tune on the frozen holdout. Every semantic change needs a development split and a
  one-time holdout report.
