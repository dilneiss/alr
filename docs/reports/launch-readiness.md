# Launch Readiness

Date: 2026-11-27  
Verdict: **not ready for a broad international launch.** Ready for a controlled technical preview
with explicit limitations.

## Checklist

| Area | Criterion | Status |
| :--- | :--- | :--- |
| Build | Workspace builds in release | pass |
| Tests | 536 passed, 0 failed, 1 release-only ignored | pass |
| Lint | Clippy `-D warnings` | pass |
| Format | `cargo fmt --all -- --check` | pass |
| Security | Default loopback bind | pass |
| Security | Tenant-safe Qdrant delete | pass (unit) |
| Security | Dependency vulnerability scan | **not run** |
| Security | Rate limiting | **missing** |
| Security | TLS/reverse-proxy guide | partial (docs only) |
| Semantics | Deterministic Kit result | pass |
| Semantics | Honest abstention/coverage reporting | pass |
| Semantics | Accuracy target (70/85/95%) | **not met**; 56.5% on 63.2% coverage |
| Semantics | Frozen holdout | **missing** |
| Learning | Teacher-call reduction proof | **not measured** |
| Performance | Reproducible HTTP benchmark | pass (this machine) |
| Performance | Multi-profile benchmarks | **missing** |
| Compatibility | Wire format contract tests | partial |
| Compatibility | JEV Cloud parity | **not tested** (no credentials) |
| Onboarding | `alr doctor` | pass |
| Onboarding | Quick Start verified end-to-end | partial; HTTP path verified, Docker not |
| Distribution | Docker image | **blocked** (daemon) |
| Distribution | Signed multiarch artifacts/SBOM | **missing** |
| Docs | Numbers synchronized with measured results | pass for README/compatibility/benchmarks |
| Docs | Docs site | **missing** |
| Playground | Functional local server | pass (`/health`, Kit endpoint) |
| Playground | UX/labs described in the brief | **not implemented as specified** |
| Launch material | Press kit/posts | **missing** |

## What can be shown safely now

- Local typed decisions through `/v1/systemone` with deterministic output.
- 83/83 Kit models executing locally, with an honest 56.5% decided accuracy and 63.2% coverage.
- 2.0 µs p50 in-process decision path and 0.35 ms p50 loopback HTTP at c=1.
- Doctor diagnostics, loopback-by-default security posture, non-root Dockerfile (unbuilt).
- 536 automated tests and zero Clippy warnings.

## What must not be claimed yet

- “JEV parity”, “perfect accuracy”, “guaranteed learning”, “infinite savings”, “GDPR/LGPD
  compliant”, or a measured speedup against cloud VLMs.
- Production readiness on ARM64/macOS or in Docker, because those paths were not executed here.
- That abstention is a correct answer; it is reported as reduced coverage.
- That the Kit result generalizes to customer domains.

## Minimum bar for public launch

1. Frozen semantic holdout with a published report.
2. Dependency scan clean or documented.
3. HTTP rate limiting and TLS deployment guide tested.
4. Docker image built, run as non-root, health check and persistence verified.
5. Release artifacts with checksums/SBOM and a rollback path.
6. Playground onboarding verified on a clean machine.
