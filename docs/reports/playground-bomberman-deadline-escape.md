# Playground Bomberman deadline-aware escape

## Changes

The previous Playground adapter delegated to a policy that placed bombs beside soft blocks without checking escape reachability, ignored the remaining fuse during escape search, and otherwise selected the first available neighboring tile. The new Playground-specific policy searches reachable useful bomb sites and checks a radius-one escape before planting. The planted bomb consumes the current tick and leaves thirteen movement ticks. Existing bombs are evaluated against their remaining fuse. The policy explicitly returns `escape_verified: false` when no verified escape exists. A conservative enemy hazard set covers current enemy positions and their neighboring horizontal destinations; decisions are re-evaluated each tick.

The renderer now spawns enemies on walkable patrol tiles, applies the player action before enemy movement, and detects direct player/enemy overlap. The independent `alr-games` environment is unchanged. The adapter validates board dimensions, positions and the Playground's single-active-bomb, radius-one fuse convention.

## Regression and live validation

Three new Rust tests reproduced the unsafe planting, late escape and unguided navigation defects before implementation and passed afterward. A new renderer regression verifies patrol spawn tiles and collision termination.

| Seed | Ticks | Verified placement decisions | Score | Remaining enemies | Terminal |
|---|---:|---:|---:|---:|---|
| 7 | 600 | 30 | 690 | 1 | No |
| 42 | 600 | 28 | 670 | 1 | No |
| 104 | 452 | 24 | 660 | 0 | Victory |
| 2026 | 600 | 27 | 560 | 2 | No |
| Total | 2252 | 109 | | | |

The four deterministic runs against the real isolated Rust HTTP handler completed without self-blast deaths or engine errors. All 109 placement decisions included a verified escape. These are finite scenario measurements, not a proof of safety against arbitrary future enemy movement or a general win-rate estimate. Three runs reached the 600-tick cap without victory. The navigation policy remains conservative and does not yet model multi-tick enemy patrol trajectories, so offensive progress and unavoidable hazard handling need further work.

## Checks

- `cargo test -p alr-cli --lib --locked`: 25 passed.
- `node --test scripts/test_playground_games.mjs`: 14 offline tests passed; live cases are opt-in.
- `cargo test -p alr-cli --test playground_live_games --locked -- --ignored --nocapture`: passed both Node live scenarios through the isolated HTTP harness.
- `cargo audit --no-fetch`: passed with three permitted maintenance warnings from cached advisories.
- `cargo clippy -p alr-cli --lib --test playground_live_games --locked -- -D warnings`, `cargo fmt --all -- --check`, `node scripts/i18n_audit.mjs --check` and `git diff --check`: passed.

No learned model, scientific threshold, or resource optimization was changed.
