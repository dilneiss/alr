# CI security audit fix — 2026-12-07

## Root cause

The workspace lockfile pinned `serde_json 1.0.154`, which is affected by:

- RUSTSEC-2026-0649 — `RawValue` deserialization from maps can skip JSON validation.
- RUSTSEC-2026-0650 — parsing untrusted JSON can overflow the stack.

Both advisories identify `serde_json >= 1.0.157` as the patched release.

## Change

- Raised the workspace dependency floor in `Cargo.toml` from `serde_json = "1.0"` to `serde_json = "1.0.157"`.
- Updated only the `serde_json` package entry and checksum in `Cargo.lock` to `1.0.157`; the remaining 336 locked dependencies were unchanged.
- Kept the existing fail-closed `cargo audit` CI step. No advisory ignores, warning suppressions, or audit bypasses were added.

## Verification

Executed against the updated lockfile:

- `cargo fmt --all -- --check` — passed.
- `cargo check --workspace --locked` — passed.
- Minimal `alr` and `alr-serve` checks, including the semantic server profile — passed.
- `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings` — passed.
- `cargo test --workspace --locked --no-fail-fast` — passed; zero failed tests. One existing wall-clock benchmark remains intentionally ignored.
- `cargo audit` and its JSON report — exit code 0, zero vulnerabilities.
- SBOM / CPU-only / minimal ONNX-free policy check — passed.
- `git diff --check` — passed.

Three existing non-blocking unmaintained-crate warnings remain: `chrono 0.4.45` (RUSTSEC-2026-0543), `number_prefix 0.4.0` (RUSTSEC-2025-0119), and `paste 1.0.15` (RUSTSEC-2024-0436). The current audit database reports no fixed upgrades for these advisories. `number_prefix` and `paste` enter through `tokenizers 0.20.4`; `chrono` is used across the workspace. They were not suppressed or changed as part of this targeted vulnerability fix.

The checks were executed locally on Windows through the development workspace. The GitHub Actions run itself must still execute after these changes are pushed; no claim of a remote green run is made here.
