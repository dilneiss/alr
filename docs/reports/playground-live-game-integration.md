# Live Playground game integration

## Changes

The artillery policy previously used the independent Worms environment's world-unit scale, upward-positive coordinates and positive-horizontal search range, whereas the Playground uses a downward-positive pixel coordinate system. The new bounded search simulates the actual renderer launch offset, velocity, wind, gravity, terrain collision and damage radius. It evaluates both firing directions and exposes the predicted impact column and hit status. The opponent in human mode also receives its shot from the Rust policy. The engine is consulted at the moment a shot is needed, not during an already launched projectile.

An isolated Axum listener exercises the production game-step handler over HTTP without opening user databases. The integration executes the embedded JavaScript in a deterministic Node VM for seven games and optionally uses Chromium/WebGL for the FPS match.

## Measured results

| Game | Ticks | HTTP decisions | Terminal |
|---|---:|---:|---|
| Snake | 240 | 240 | No |
| Dino | 240 | 240 | No |
| Pong | 240 | 240 | No |
| Blackjack | 3 | 3 | Yes |
| Bomberman | 183 | 183 | Yes |
| Tetris | 240 | 240 | No |
| Worms | 485 | 5 | Yes |
| FPS | 28 | 28 | Yes |
| Total | 1659 | 1179 | |

Worms' predicted damage matched the observed renderer damage for each resolved shot. FPS reached 10 eliminations, 500 points and 10 remaining rounds from its initial 30 rounds. The deterministic sample is not a population-level win-rate estimate.

## Reproduction and validation

- `cargo test -p alr-cli --lib --locked`: 22 passed.
- `node --test scripts/test_playground_games.mjs`: 13 passed; live integration intentionally skipped without its isolated endpoint.
- `cargo test -p alr-cli --test playground_live_games --locked -- --ignored --nocapture`: passed.
- Same command with `ALR_LIVE_BROWSER=1`: passed, including live FPS/WebGL and eight-game rendering.
- `cargo clippy -p alr-cli --lib --test playground_live_games --locked -- -D warnings`: passed.
- `cargo fmt --all -- --check`: passed.
- `node scripts/i18n_audit.mjs --check`: 578 candidates covered.
- `cargo audit --no-fetch`: passed with three permitted maintenance warnings.

The isolated HTTP server uses the actual game route handler but does not certify the production server's authentication or deployment. Four games were deliberately capped at 240 ticks, so complete matches for those games and multi-seed qualification remain pending. No learned model, scientific gate, or resource budget changed.
