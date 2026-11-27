# ALR — Initial Audit

Date: 2026-11-27  
Baseline revision: `64a3d4f` plus the uncommitted audit changes described below  
Environment: Windows 11 Pro 10.0.26300, Intel i7-13650HX (14C/20T), 63.7 GB RAM, Rust 1.100.0

## 1. Executive summary

The repository is a real multi-crate Rust workspace (12 crates plus several binaries and 30+
integration-test targets), not a demo-only project. The baseline built, passed 536 tests, and had
zero Clippy warnings. The audit still found material correctness and trust problems:

1. `QdrantSemanticMemoryStore::delete` discarded `tenant_id`.
2. The Playground and MCP server bound to `0.0.0.0` by default.
3. Kit-JEV scoring was not reproducible and counted `Noul = 0.5` (abstention) as a correct “yes”.
4. `JevTypedJudgeEngine` returned stored expected answers when a request matched a preset exactly.
5. The `benchmark-vlm` command printed invented external-service comparisons and a GDPR/LGPD
   compliance claim that no test or assessment supported.
6. CI's formatting gate was disabled with `|| true`, and the workspace was not formatted.
7. The performance test used a wall-clock threshold in debug builds.
8. Docker published services on every interface, enabled Qdrant CORS, ran as root, and built
   without the committed lockfile.

The tenant, bind, determinism, abstention, preset, CI, performance and Docker findings are fixed or
partially fixed, with regression tests where applicable. Semantic accuracy remains low and is
the largest open risk. No JEV Cloud comparison was performed: no authorized credentials were used.

## 2. Baseline before changes

| Check | Result | Evidence |
| :--- | ---: | :--- |
| `cargo test --workspace --no-fail-fast` | **533 passed, 1 failed** | `data/audit/baseline-tests.log` |
| Failure | `test_jev_and_agentscope_superiority_benchmark`: 55.24 µs in debug, assertion `< 50 µs` | baseline log |
| `cargo clippy --workspace --all-targets --all-features -- -D warnings` | **0 warnings** | `data/audit/baseline-clippy.log` |
| `cargo fmt --all -- --check` | could not run: rustfmt missing; later 61 formatting hunks | `data/audit/baseline-fmt.log` |
| Kit-JEV | 83/83 models, 2,053 questions, 1,431 answer-key checks, **702 reported correct (49.1%)** | prior Playground report |
| HTTP, 10k requests, c=1 | 0.52 ms p50, 1,744.8 req/s, 0 failures | `docs/benchmarks.md` baseline |
| HTTP, 10k requests, c=50 | 10.05 ms p50, 4,647.4 req/s, 0 failures | `docs/benchmarks.md` baseline |
| Internal rule/Q-table | 2.5 µs per decision | `benchmark-vlm` baseline |

The 702 figure was not stable. Repeated runs produced 695, 698 and 702 correct answers because
`evaluate_choice` iterated a `HashMap` and broke equal-probability ties by iteration order.

## 3. Findings

Severity: **P0** blocks trust or security; **P1** blocks adoption; **P2** quality/adoption;
**P3** strategic. Status is as of this audit, not a promise for later phases.

| # | Sev. | Finding | Impact | Effort | Status |
| :-- | :-- | :--- | :--- | :--- | :--- |
| 1 | P0 | Qdrant delete ignored tenant and sent only IDs | Cross-tenant deletion if an ID was known | S | **Fixed, unit-tested** |
| 2 | P0 | Playground/MCP default bind `0.0.0.0` | Accidental LAN exposure of authenticated and unauthenticated routes | S | **Fixed, runtime-verified** |
| 3 | P0 | `Choice` tie-breaking depended on `HashMap` order | Non-reproducible answers and Kit scores | S | **Fixed, two-run test** |
| 4 | P0 | Kit scoring treated `Noul = 0.5` as “yes” | 340 false positives were abstentions; headline accuracy was misleading | M | **Fixed; coverage now reported** |
| 5 | P0 | `benchmark-vlm` printed fabricated VLM comparisons and compliance claim | Violates the project's evidence rules; can mislead users | M | **Fixed for speedup/cost/compliance; legacy doc remains illustrative** |
| 6 | P0 | Performance test asserted a debug-build wall-clock bound | False failure; pressure to weaken a valid test | S | **Fixed: release-gated, passes at 4.69 µs** |
| 7 | P0 | CI formatting gate used `cargo fmt --check \|\| true` | Formatting regressions could never fail CI | S | **Fixed; workspace formatted** |
| 8 | P1 | Kit agreement is low once abstention is separated | 56.5% accuracy on 63.2% coverage; `Noul` coverage is only 14.3% | XL | **Open** |
| 9 | P1 | `JevTypedJudgeEngine` served stored preset answers on exact match | Benchmark/production contamination | M | **Fixed: default `new()` is honest; `demo()` is explicit and tested** |
| 10 | P1 | No frozen train/validation/test/holdout split for semantic work | Tuning on Kit risks overfitting and leakage | L | **Open** |
| 11 | P1 | Docker build not verified in this environment | Daemon unavailable; image behavior/health/non-root unproven | M | **Blocked (Docker daemon)** |
| 12 | P1 | No dependency vulnerability scan (`cargo audit`/`cargo deny` absent) | Unknown transitive risk | S | **Not run** |
| 13 | P1 | Playground session cookie is `HttpOnly; SameSite=Strict` but not `Secure` | Behind TLS the cookie can travel over HTTP if misconfigured | S | **Open** |
| 14 | P1 | No HTTP rate limiting on the decision API | Resource exhaustion under hostile load | M | **Open** |
| 15 | P2 | 30+ test binaries and a 11k-line `main.rs` | Slow iteration, high review cost, weak module boundaries | L | **Open** |
| 16 | P2 | Docs quoted old Kit and performance numbers | Inconsistent public evidence | S | **Fixed for README/compatibility/benchmarks** |
| 17 | P2 | No `alr doctor` command | Onboarding failures were opaque | M | **Fixed and exercised** |
| 18 | P2 | Docker image ran as root and did not use `Cargo.lock` | Larger attack surface, non-reproducible dependency resolution | S | **Fixed in Dockerfile; build unverified** |
| 19 | P2 | Qdrant is an optional external service but some copy implied semantic parity | Users may overestimate offline retrieval quality | S | **Partially fixed in docs** |
| 20 | P3 | No multiarch release pipeline, SBOM, signed provenance or package-manager manifests | Distribution is manual | XL | **Not implemented** |

## 4. Security review notes

Verified in code and runtime:

- API tokens and Playground passwords are compared with a constant-time routine.
- Playground session cookies are `HttpOnly; SameSite=Strict; Path=/`.
- Playground request bodies are capped at 4 MB; the teacher adapter at 1 MB.
- The teacher adapter already bound to loopback before this audit.
- `resolve_bind_ip()` reads `ALR_BIND_HOST`, defaults to `127.0.0.1`, rejects empty/invalid values,
  and warns when a non-loopback bind has no `ALR_API_KEY`.
- Qdrant delete now uses a `must` filter with both `tenant_id` and `has_id`.
- Compose publishes `3000`, `3800`, `4000`, `6333` and `6334` on `127.0.0.1` only and disables
  Qdrant CORS.
- The container now creates and uses UID 10001, copies the lockfile, builds with `--locked`, and
  health-checks `/health`.

Not verified or not present:

- No `cargo audit`, `cargo deny`, secret scanner or SBOM generation was run.
- No TLS termination is built in; production must use a reverse proxy.
- No HTTP rate limiting was found on the public decision path.
- No formal SOC 2, GDPR or LGPD assessment exists; such claims must not be repeated.

## 5. Test-quality observations

- The suite is broad (536 passing tests) but mostly example-driven; many tests assert that a demo
  returns a value rather than a calibrated behavioral property.
- The Kit test previously asserted only execution and minimum counts. It now also checks stable
  metrics and the separation between correct, incorrect and abstained decisions.
- There is no frozen semantic holdout. Any future accuracy work must create one before tuning.
- Wall-clock tests must be release-only or use generous environment-aware bounds.
- The repository's `AGENTS.md` says “50 tests”; the actual suite is much larger. Documentation and
  test-count claims should be generated from a script, not maintained by hand.

## 6. Priority order

1. Freeze a semantic development/holdout split and measure per-primitive coverage before changing
   heuristics (P0/P1).
2. Audit and, if necessary, remove the exact-preset shortcut in `JevTypedJudgeEngine` (P0 trust).
3. Add dependency scanning and a minimal HTTP rate limiter (P1 security).
4. Verify the Docker image on a machine with a running daemon; run as non-root and check health
   (P1 distribution).
5. Split `alr-cli` into modules only where it unlocks testing (P2 maintainability).
6. Build the multiarch release/SBOM pipeline after the semantic and security work stabilizes (P3).

## 7. Explicit limitations of this audit

- This was a targeted audit plus automated workspace checks, not a line-by-line review of all 2,026
  indexed files.
- No authorized JEV Cloud credentials were available, so no controlled ALR-vs-JEV comparison exists.
- Docker was installed but its daemon was not running; the image was not built or started.
- ARM64 and macOS builds were not executed in this environment.
- The semantic numbers describe the bundled Kit-JEV answer key, not production domains.
