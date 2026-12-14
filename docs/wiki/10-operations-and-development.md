# Operations and development

## Common commands

From the repository root:

```sh
# Evaluate an example request
cargo run --locked -p alr-cli --no-default-features --bin alr -- decisions --input examples/decisions/support_refund_escalation.json

# Start the local Playground
cargo run --release -p alr-cli -- playground --port 3000

# Run the workspace test suite
cargo test --workspace

# Run Clippy with the repository's strict warning policy
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

These commands are documented entry points; this wiki authoring turn did not run them. Check [Operations](../operations.md), [CI workflows](../../.github/workflows/), and [README_DEMOS.md](../../README_DEMOS.md) for the exact current workflow and demo catalog.

## Reproducible changes

- Start from a clean, identified source snapshot.
- Make a narrowly scoped change and preserve unrelated worktree/index modifications.
- Use locked dependency resolution for reproducible builds.
- Run the checks relevant to the changed area, then the broader required checks.
- Save logs and raw per-item evidence when results support a scientific claim.
- Do not stage build caches, local databases, or untracked telemetry dumps.
- Requalify accuracy after changes to source, model, dataset, or policy.

## Space hygiene

The repository has previously accumulated very large build artifacts. Its root Cargo manifest disables incremental compilation in dev and test profiles and documents this as a storage-control choice. Keep generated artifacts out of version control. Before removing large files, confirm that they are disposable build/cache output; preserve datasets, frozen artifacts, reports, and local user data.

Useful commands for inspection (run only from the repository root):

```sh
git status --short
git ls-files
cargo clean
```

`cargo clean` removes Cargo's build output for this workspace. Use it only when no build or evaluation is running and you are willing to rebuild. It does not remove untracked data outside Cargo's target directory.

## Deployment checks

- Protect API routes with environment-specific credentials.
- Keep secrets outside the repository and rotate exposed credentials.
- Verify readiness and health checks after startup.
- Confirm the service binds only to intended network interfaces.
- Test backups and recovery before relying on persistence.
- Observe logs and resource use without exposing private data.
- Verify exact GitHub Actions runs by commit SHA when validating a release.

The [production runtime guide](../production-runtime.md) and [installation guide](../installation.md) contain more deployment details.

## Contributing

1. Read [AGENTS.md](../../AGENTS.md) and the relevant crate documentation.
2. Find the smallest relevant test set and understand existing evidence.
3. Preserve unrelated staged and unstaged work.
4. Keep new documentation in English, following repository language policy.
5. Report what changed, what was actually checked, and what remains unverified.
