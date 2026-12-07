# Playground Tetris reachable placement plans

## Changes

The previous placement search evaluated arbitrary columns and rotations at the current row and moved the renderer's piece directly to the chosen configuration. Two regression cases reproduced the resulting defects: a piece could cross a solid wall to reach a favorable landing, and an already blocked spawn could be rescued by teleporting it to another column.

The new search starts at the actual position and orientation. Each graph edge applies one legal lateral movement, clockwise rotation, or wait, followed by one gravity step. A blocked descent ends the path at the locking position. The graph is finite because every nonterminal edge advances the row. Candidate landings are evaluated after completed rows are removed. The API retains the PLACE result with rotation, column and landing row, adding the legal `steps` sequence; the renderer executes only its first movement before gravity and requests a new decision on the next tick. Invalid initial or intermediate collisions are rejected rather than silently repositioning the piece.

## Validation

| Seed | Verified paths | Locked pieces | Score | Terminal |
|---|---:|---:|---:|---|
| 7 | 600 | 33 | 1320 | No |
| 42 | 600 | 33 | 1320 | No |
| 104 | 600 | 32 | 1440 | No |
| Total | 1800 | 98 | 4080 | |

Each returned path was replayed against the embedded JavaScript collision and rotation functions, asserting that every intermediate move was legal, gravity locked only at the last step, and the resulting column, row and orientation matched the Rust prediction. All three runs reached their predetermined 600-tick cap and cleared lines. This is a bounded correctness measurement, not a complete-game or optimal-play guarantee.

- The two new Rust regressions failed before the fix and passed afterward.
- `cargo test -p alr-cli --lib --locked`: 27 passed.
- `node --test scripts/test_playground_games.mjs`: 15 offline tests passed (before the additional opt-in live path-replay case was added).
- `cargo test -p alr-cli --test playground_live_games --locked -- --ignored --nocapture`: passed, including all three live Node scenarios.
- `cargo clippy -p alr-cli --lib --test playground_live_games --locked -- -D warnings`: passed.
- `cargo fmt --all -- --check`, `node scripts/i18n_audit.mjs --check` (578 candidates) and `git diff --check`: passed.
- `cargo audit --no-fetch`: passed with three permitted maintenance warnings from cached advisories.

## Limits

The search models the existing renderer's simplified rotation rules and immediate locking, not official wall-kick or lock-delay mechanics. It optimizes the current piece rather than planning across future pieces. The live test uses the isolated production game handler and JavaScript VM; the complete deployed server and real browser were not retested this round. No model weights, scientific acceptance gates, or resource optimizations were changed.
