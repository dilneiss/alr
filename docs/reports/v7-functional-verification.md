# ALR V7 — Phase 5 Functional Matrix, Polyglot SDKs, Docker & Cross-Platform Verification

**Evidence Sources:**
- `data/audit/v7/v7-functional-matrix.json`
- `data/audit/v7/v7-docker-verify.json`
- `scripts/verify_v7_p5_all.py`
- `tests/v7_transport_parity_tests.rs`

---

## 1. Executive Summary

Phase 5 evaluated end-to-end functional correctness across all 23 workspace crates, live polyglot SDK parity across both `alr-minimal.exe` (`--no-default-features`) and full `alr.exe` (default ONNX features), minimal Linux ELF binary sizing (`<= 20 MiB`), ARM64 cross-compilation, and containerized Docker builds.

- **Workspace Crate Matrix (`P5.1` — Validated):** All **23 workspace crates** compiled and passed their tests (`296` tests in the per-crate matrix breakdown, `0` failed, `0` ignored).
- **Dual-Binary Live Polyglot SDK Parity (`P5.1` — Validated):** Python (REST + MCP), PHP 8.4, Laravel, Node 24 TypeScript, Rust CLI, and `/api/v1/decisions` passed with identical behavior (`all_ok: true`) on **both** `target/release/alr-minimal.exe` (`21,003,264 B`) and `target/release/alr.exe` (`41,959,936 B`).
- **Docker `alr:minimal` & Minimal ELF (`P5.2` — Partially Validated):** Stripped Linux `x86_64` ELF `/usr/local/bin/alr` in `alr:minimal` measured **`17,967,120 B` (`17.13 MiB <= 20 MiB` -> pass)** inside a **`118,312,412 B` (`112.83 MiB`)** Debian image with `libstdc++.so.6` verified via `ldconfig`.
- **ARM64 Cross-Compilation (`P5.2` — Partially Validated):** `cargo check --target aarch64-unknown-linux-gnu --locked` passed cleanly on all **12 pure-Rust crates**; full `--workspace` cross-check failed at `ring v0.17.14` because `aarch64-linux-gnu-gcc` is absent on the Windows host.
- **Host Block Disclosure (`alr:semantic` & Live Containers):** `docker build -t alr:semantic .` compiled past `openssl-sys` before the Windows WSL2 VM wedged (`vmmem WorkingSet=0`) at `thread_local v1.1.10`, and after a host restart the Docker Desktop daemon remained stopped (`open //./pipe/dockerDesktopLinuxEngine` not found). Consequently, `alr:semantic` image completion and live container REST/MCP/health/persistence/restart/rollback/RSS tests remain blocked by host environment state.

---

## 2. 23-Crate Workspace Functional Matrix

Executed via `scripts/verify_v7_p5_all.py --mode matrix` (`0` failures, `0` ignored across all 23 crates; crate unit/integration counts total `296` tests in the matrix breakdown):

| Crate | Matrix Tests Passed | Failed | Ignored | Role Summary |
|---|---:|---:|---:|---|
| `alr-core` | 7 | 0 | 0 | Core I/O-free state, action, decision, experience, and ticket primitives |
| `alr-spatial` | 4 | 0 | 0 | Spatial grid/coordinate math |
| `alr-execution` | 6 | 0 | 0 | Safe rate-limited input controller (`dry_run` + emergency stop) |
| `alr-sandbox` | 4 | 0 | 0 | Sandboxed execution guards |
| `alr-validation` | 0 | 0 | 0 | Validation types & contract helpers |
| `alr-world` | 0 | 0 | 0 | World model abstractions |
| `alr-perception` | 14 | 0 | 0 | RGBA frame processing and visual detectors |
| `alr-models` | 105 | 0 | 0 | Sparse classifiers, `CompiledDomainIndex`, `VersionedDecisionCache`, open-world & continual learning |
| `alr-snake` | 5 | 0 | 0 | Discrete Snake physics, rendering, and benchmarks |
| `alr-learning` | 5 | 0 | 0 | Tabular Q-Learning, experience replay, reward shaping |
| `alr-improvement` | 0 | 0 | 0 | Iterative improvement contracts |
| `alr-multiagent` | 0 | 0 | 0 | Multi-agent coordination primitives |
| `alr-llm` | 0 | 0 | 0 | Optional teacher fallback traits and OpenAI-compatible client |
| `alr-memory` | 5 | 0 | 0 | SQLite WAL store, Qdrant tenant-isolated semantic store, evaluator |
| `alr-browser` | 2 | 0 | 0 | Chrome CDP driver and self-verifying browser actions |
| `alr-connectors` | 20 | 0 | 0 | External REST/SaaS connectors, allowlists, HMAC webhooks, approvals, circuit breakers |
| `alr-semantic` | 4 | 0 | 0 | Verified ONNX `E5OnnxEncoder` & `NliOnnxBackend`, `ModelStore`, SHA-256 verification |
| `alr-environment` | 2 | 0 | 0 | Environment adapters |
| `alr-transfer` | 0 | 0 | 0 | Knowledge transfer abstractions |
| `alr-games` | 25 | 0 | 0 | Multi-game agent environments |
| `alr-agent` | 41 | 0 | 0 | SystemOne/JEV loop, trust boundaries, security auditor, loop/budget/idempotency guards |
| `alr-mcp` | 0 | 0 | 0 | JSON-RPC / HTTP MCP server (`alr.decide` + shared cached services) |
| `alr-cli` | 47 | 0 | 0 | Unified CLI, Playground server, Learning Lab, cross-surface integration suites |
| **Total (23 crates)** | **296** | **0** | **0** | **All crates pass matrix verification** |

Additionally, the dedicated cross-transport parity suite (`cargo test --test v7_transport_parity_tests`) passed (`2 passed; 0 failed`).

---

## 3. Dual-Binary Live Polyglot SDK Parity

Both release binaries were started live and exercised end-to-end across REST, MCP, and CLI transports (`all_ok: true` for both):

| Binary Target | Features | Size (Bytes / MiB) | Status |
|---|---|---|---|
| `target/release/alr-minimal.exe` | `--no-default-features` | `21,003,264` (`20.03 MiB`) | `all_ok: true` |
| `target/release/alr.exe` | Default (`onnx`) | `41,959,936` (`40.02 MiB`) | `all_ok: true` |

Verified client integrations (identical behavior on both binaries):

| Ecosystem / Surface | Test Harness / Command | Result |
|---|---|---|
| Python (REST + MCP) | `examples/integrations/python/client.py --live-both` | **Passed** |
| PHP 8.4 | `examples/integrations/php/client.php` | **Passed** |
| Laravel Service | `examples/integrations/php/AlrDecisionService.php --live` (`lab_version = "v2"`) | **Passed** |
| TypeScript (Node 24) | `examples/integrations/typescript/client.ts --live` | **Passed** |
| Rust CLI | `alr decide` | **Passed** |
| Web Playground API | `/api/v1/decisions` | **Passed** |

---

## 4. Docker Build Fixes, Minimal Binary Sizing & Cross-Platform Check

### 4.1 Container Packaging Fixes
Two latent container build issues were resolved during verification:
1. Added `.dockerignore` excluding `target/`, `.git/`, `models/`, `data/`, `.github/`, `tests/`, and `examples/` from Docker build context.
2. Updated `Dockerfile`:
   - Added `COPY static/ static/` in the `builder` stage for compile-time embedded static assets referenced by `crates/alr-connectors/src/trading_desk.rs`.
   - Installed `libssl-dev` in `builder` so `openssl-sys` builds cleanly under default (`onnx`) features.

### 4.2 Binary Size & Docker Image Measurements (`<= 20 MiB` Target)

Release builds use `[profile.release]` (`opt-level = 3`, `lto = true`, `codegen-units = 1`, `strip = "symbols"`) with `image` pruned to `["png", "jpeg", "webp"]`:

| Artifact | Platform / Format | Features | Measured Size | Target (`<= 20 MiB`) | Notes |
|---|---|---|---:|---|---|
| Docker `alr:minimal` ELF (`/usr/local/bin/alr`) | Linux `x86_64` ELF (stripped) | `--no-default-features` | **`17,967,120 B` (`17.13 MiB`)** | **Pass** | Built cleanly in `257.8s` |
| Docker `alr:minimal` image | Debian runtime image | `--no-default-features` | **`118,312,412 B` (`112.83 MiB`)** | N/A | `ldconfig -p` confirms `libstdc++.so.6` present |
| `target/release/alr-minimal.exe` | Windows `x86_64` MSVC PE | `--no-default-features` | `21,003,264 B` (`20.03 MiB`) | `+31.7 KiB` over | Reduced from `22,747,136 B` (`21.69 MiB`); Windows CRT + bundled SQLite + ~1.2 MB `playground_server.rs` HTML |
| `target/release/alr.exe` | Windows `x86_64` MSVC PE | Default (`onnx`) | `41,959,936 B` (`40.02 MiB`) | N/A | Full ONNX runtime build |

### 4.3 ARM64 (`aarch64-unknown-linux-gnu`) Check
- `rustup target list --installed` includes `aarch64-unknown-linux-gnu`.
- `cargo check --target aarch64-unknown-linux-gnu --locked` **passed cleanly on all 12 pure-Rust crates**:
  `alr-core`, `alr-spatial`, `alr-execution`, `alr-sandbox`, `alr-validation`, `alr-world`, `alr-perception`, `alr-models`, `alr-snake`, `alr-learning`, `alr-improvement`, `alr-multiagent`.
- Full `--workspace` cross-check failed at `ring v0.17.14` due to the absence of `aarch64-linux-gnu-gcc` C cross-compiler on the Windows host.

### 4.4 Blocked Items (Honest Status)
- **`alr:semantic` Docker image & live container tests:** `docker build -t alr:semantic .` passed `openssl-sys` compilation before host WSL2 VM memory/process wedged (`vmmem WorkingSet=0`) at `Compiling thread_local v1.1.10`. After a host restart, the Docker Desktop Linux engine pipe (`//./pipe/dockerDesktopLinuxEngine`) was unavailable. Live container REST/MCP/health/persistence/restart/rollback/RSS runtime checks were therefore not executed.
