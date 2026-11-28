# ALR V7 Report — Fault Tolerance, Stability Soak, Fuzzing, Dependency Security & Binary Footprint (P4.1–P4.2)

- **Artifact sources:** `data/audit/v7/v7-stability-soak.json`, `data/audit/v7/v7-security.json`
- **Verification suites:** `tests/v7_reliability_and_security_tests.rs` (`5 passed`), `tests/v6_security_certification_tests.rs` (`4 passed`), `tests/phase31_real_engines_playground_tests.rs` (`9 passed`), `deny.toml`
- **Cargo release profile (`Cargo.toml`):** `opt-level = 3`, `lto = true`, `codegen-units = 1`, `strip = "symbols"`

---

## 1. Fault Tolerance, Storage Drills & Property Fuzzing (`P4.1` / `P4.2`)

| Test Case / Drill | Suite | Verified Behavior | Result |
|---|---|---|---|
| Read-only `lifecycle.json` + `v2.json` dir collision | `v7_reliability_and_security_tests` | `compile_and_save` returns `Err`, cleans `.part` temps; active snapshot in `ConcurrentSkillRegistry` stays healthy | **Pass** |
| Orphan `.part` crash recovery + corrupted `lifecycle.json` | `v6_security_certification_tests` + `v7_p4_soak` | Reopened `CompiledSkillStore` skips `.part` files cleanly and refuses corrupted indexes | **Pass** |
| `ALRCS2` truncation, bit-flip & 150-case random/magic fuzzing | `v7_reliability_and_security_tests` | Every truncated prefix, extra byte, bit-flip & malformed magic buffer rejected (`0` panics) | **Pass** |
| 240-case UTF-8/XSS/SQLi/emoji/8KB fuzz on IntentRepr, Index, JEV | `v7_reliability_and_security_tests` | Finite bounded probabilities, zero panics, `action_authorized == false` ALWAYS | **Pass** |
| Path traversal, null-byte & length fuzz on `validate_safe_id` | `v7_reliability_and_security_tests` | All traversal/control/oversize IDs rejected; `SecretRedactor::redact_pii` strips Bearer/API keys/CPF/cards | **Pass** |
| Malformed JSON, empty questions, oversize (`413`), unknown MCP RPC | `v7_reliability_and_security_tests` | Clean `4xx` / `-32601` error responses, subsequent valid calls return `200 OK` | **Pass** |

---

## 2. Timed Multi-Client Stability Soak (`12s` Sustained Load, `P4.1`)

Executed against live isolated `target/release/alr-minimal.exe` (`--no-default-features`) child processes (`alr playground` + `alr mcp`) with `16` async HTTP/MCP workers hammering `/v1/systemone`, `/api/v1/decisions`, and `/mcp` plus `4` `ConcurrentSkillRegistry` reader threads and mid-run shadow compile -> promote -> rollback:

| Metric | Observed Value |
|---|---|
| Soak duration | `12 s` (`1.0 s` telemetry sampling) |
| Total HTTP/MCP requests completed | **`332,533` (`0` errors, `~27,711 req/s` sustained)** |
| Concurrent `ConcurrentSkillRegistry` reads | **`2,234,595`** across live promotion + rollback |
| `alr mcp` RSS / Peak RSS trajectory | `14.20 MiB` (`s1`) -> `14.16 MiB` (`s12`), Peak RSS **`14,499,840 B` (`13.83 MiB`)** (flat from `s8`–`s12`) |
| `alr playground` RSS / Peak RSS trajectory | `18.13 MiB` (`s1`) -> `21.18 MiB` (`s12`), Peak RSS **`21,606,400 B` (`20.61 MiB`)** |
| Window latency drift (`p50`) | `300.7 µs` (`s1`) -> **`287.7 µs` (`s12`)** |
| Post-soak `.part` crash recovery check | **`true`** |

---

## 3. Dependency Trim, Supply Chain Audit & Binary Sizing (`P4.2`)

### 3.1 Image Codec Feature Trim (`Cargo.toml`)
`image = "0.25"` was only called in a single place (`crates/alr-cli/src/real_engines.rs` via `image::load_from_memory` -> `to_rgba8()`). Restricting workspace features to `default-features = false, features = ["png", "jpeg", "webp"]` removed `rav1e`, `ravif`, `av-scenechange`, `exr`, `tiff`, `moxcms`, `qoi`, `avif-serialize`, `av1-grain`, and `pxfm` without breaking functionality (`phase31_real_engines_playground_tests`: `9 passed`):

- `Cargo.lock` resolved package count: `391` -> **`331` (`-60` packages)**
- Minimal dependency tree (`cargo tree -p alr-cli --no-default-features -e normal`): `767` -> **`634` lines**, **`0`** `ort` / `tokenizers` / `ndarray` / `native-tls` crates
- Semantic dependency tree (`--features onnx`): **`730` lines**
- Remaining duplicate minor versions observed in minimal tree: `base64` (`0.22.1` + `0.23.1`), `getrandom` (`0.2.17` + `0.4.3`), `thiserror` (`1.0.69` + `2.0.21`), `windows-sys` (`0.59.0` + `0.61.2`).

### 3.2 Binary Sizes (`x86_64-pc-windows-msvc`, `opt-level = 3`, `lto = true`, `codegen-units = 1`, `strip = "symbols"`)

| Binary Variant | Before Trim (`lto = "thin"`) | After Trim (`lto = true`) | `<= 20 MiB` Target Status |
|---|---:|---:|---|
| `alr-minimal.exe` (`--no-default-features`) | `22,747,136 B` (`21.69 MiB`) | **`21,003,264 B` (`20.03 MiB` / `21.00 MB`)** | `false` by `31,744 B` (`+0.03 MiB`) on Windows MSVC PE |
| `alr.exe` (`--features onnx`) | `43,714,048 B` (`41.69 MiB`) | **`41,959,936 B` (`40.02 MiB` / `41.96 MB`)** | Includes ONNX Runtime + tokenizers + ndarray |

> [!NOTE]
> On Windows `x86_64-pc-windows-msvc`, `alr-minimal.exe` dropped from `21.69 MiB` -> `20.03 MiB` (just `31.7 KiB` over the `20 MiB` threshold) because `alr-cli` bundles `rusqlite`, `rustls`/`ring`, `axum`/`reqwest`, `clap`, and large embedded HTML UI assets (`playground_server.rs` ~`1.2 MB`). Linux stripped ELF size (`alr:minimal` in Docker) is measured separately in Phase 5 (`docs/reports/v7-functional-verification.md`).

### 3.3 Supply-Chain Tooling Availability
- **`deny.toml`:** Created and committed at workspace root covering OSI licenses, yanked crate bans, wildcard bans, and crates.io source enforcement.
- **`cargo-audit` / `cargo-deny`:** Checked via `cargo audit --version` and `cargo deny --version` — **neither CLI plugin is installed (`installed: false`)** on this workstation, so automated CVE advisory scanning remains to be executed in CI or an environment with `cargo-audit`/`cargo-deny` installed.
