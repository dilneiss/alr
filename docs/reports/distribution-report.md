# Distribution Report

Date: 2026-11-27

## 1. Current state

| Item | Status | Notes |
| :--- | :--- | :--- |
| Rust workspace build | validated | `cargo build --release -p alr-cli` |
| Licenses | present | `LICENSE` (`MIT`); workspace declares `MIT` (updated 2026-11-30 from `LICENSE-MIT` / `LICENSE-APACHE` dual license) |
| Dockerfile | updated, **not built** | non-root UID 10001, lockfile, `--locked`, `/health` |
| Docker Compose | updated, **not started** | loopback ports, Qdrant CORS disabled |
| Multiarch image | not implemented | no buildx workflow |
| GitHub Container Registry | not implemented | no publish workflow |
| Binaries (Linux/Windows/macOS, x86_64/ARM64) | not produced | no release workflow |
| SHA-256 checksums | not produced | — |
| SBOM | not produced | — |
| Build provenance | not produced | — |
| crates.io | not published | names and ownership not verified |
| Homebrew/Scoop/Winget | not implemented | requirements not verified |
| Changelog | not generated from commits | existing docs only |

No package, image or release was published in this pass.

## 2. Docker verification plan

Once a Docker daemon is available:

```bash
docker build -t alr:audit .
docker run --rm -p 127.0.0.1:3000:3000 \
  -e ALR_API_KEY=test-token \
  -e ALR_PLAYGROUND_PASSWORD=test-password \
  alr:audit
curl -fsS http://127.0.0.1:3000/health
docker run --rm alr:audit id   # must not be uid 0
```

Then verify SQLite persistence with a named volume, restart, and confirm state survives. Multiarch:

```bash
docker buildx build --platform linux/amd64,linux/arm64 -t alr:test --load .
```

This was **not executed**: `docker build` failed because the Docker Desktop Linux engine pipe was not
available. The Dockerfile changes are therefore code-reviewed, not runtime-validated.

## 3. Release pipeline proposal

1. Tag-driven workflow (`v*`) with a clean checkout and `--locked` builds.
2. Matrix: Linux x86_64/ARM64, Windows x86_64, macOS ARM64 (x86_64 if runners allow).
3. Archive binaries, generate SHA-256 files and an SBOM (e.g. `cargo cyclonedx`).
4. Attach artifacts to a draft GitHub Release; require manual approval before publishing.
5. Build and push a multiarch image only after tests and smoke checks pass.
6. Do not auto-update production from `main`; use versioned, checksummed artifacts with rollback.

## 4. Blockers

- No Docker daemon in this environment.
- No authorized release/publish action; the project rules forbid publishing without approval.
- Package-manager names and ownership were not checked; do not claim availability.
