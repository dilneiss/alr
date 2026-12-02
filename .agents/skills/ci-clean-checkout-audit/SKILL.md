---
name: ci-clean-checkout-audit
description: Audit and fix clean-checkout, cross-platform POSIX, `.gitignore`, CRLF-vs-LF manifest digest, and `--no-default-features` CI failures in this Rust Cargo workspace.
---

# CI Clean-Checkout & Cross-Platform Parity Audit

Use this workflow whenever GitHub Actions Linux/ARM64 CI fails on tests or checks that pass in a populated local Windows workspace.

## 1. Identify What CI Actually Sees

1. Inspect `.github/workflows/ci.yml` and `.github/workflows/release.yml` for the exact CI commands:
   - `cargo fmt --all -- --check`
   - `cargo check --workspace --locked`
   - `cargo clippy --workspace --all-targets --all-features --locked -- -D warnings`
   - `cargo test --workspace --locked --no-fail-fast`
   - `cargo check -p alr-cli --bin alr --no-default-features --locked`
   - `cargo tree -p alr-cli --no-default-features -e normal --locked` (must stay free of ONNX/GPU crates)
2. Compare local disk state against `git ls-files` and `.gitignore`:
   - `models/frozen/*/candidates/`, `models/frozen/*/artifacts/`, `*.log`, and `data/datasets/dev_export/` are gitignored and **do not exist** on CI runners.
   - Text files committed under Git `i/lf` may match legacy Windows `CRLF` manifests locally yet check out with `LF` bytes and altered SHA-256 digests on Linux CI.

## 2. Manifest & Path Portability Rules

1. **Normalize legacy Windows separators** (`\` -> `/`) inside manifest resolution helpers (e.g. `crates/alr-models/src/frozen_candidate.rs::resolve_rel_path`), because `Path::join("dir\\file")` fails on POSIX.
2. **Never delete tamper/verify checks** to quiet CI:
   - Generate tiny synthetic fixtures in `std::env::temp_dir()` inside integration tests so byte-tampering (`ALRKA1` / `SparseLinearClassifier` / `CompressedSparseV2`) and verify-only checks always run on CI even without gitignored binaries.
   - For historical frozen bundles (`v8.3..v8.7`) that depend on gitignored paths or CRLF-hashed text manifests, skip gracefully via a readiness helper (`frozen_bundle_files_ready`), while unconditionally validating committed POSIX-clean bundles (`v8.8+`).
   - Test both synthetic LF-vs-CRLF skipping and backslash resolution with unit/integration tests.
3. Keep cross-platform tests free of hardcoded `.exe` binaries, `powershell`, or Windows backslashes.

## 3. Ruled-Out Dead Ends

- Do **not** un-ignore multi-megabyte frozen binary directories (`candidates/`, `artifacts/`) or raw evaluation logs just to force historical manifests to pass CI.
- Do **not** rewrite legacy frozen `submission-manifest.json` SHA-256 digests to match LF; historical frozen digests are immutable evidence records.

## 4. Verification Before Pushing

Run locally before every CI-facing commit:
```powershell
cargo fmt --all -- --check
cargo test -p alr-models --test v8_9_evaluator_support_tests --offline --locked
cargo test -p alr-models --lib frozen_candidate::tests --offline --locked
cargo check -p alr-cli --bin alr --no-default-features --offline --locked
cargo clippy --workspace --all-targets --all-features --offline --locked -- -D warnings
```
