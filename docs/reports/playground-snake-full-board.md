# Playground Snake full-board validation

Two regression tests reproduced a missed adjacent food shortcut and an invalid cycle closure for odd-width, even-height boards. The corrected policy constructs a valid cycle for either even dimension, validates body geometry, occupancy and direction, and chooses forward shortcuts without crossing the tail or skipping food. Arbitrary non-cycle-ordered states retain a legal-move reachable-space fallback, not a full-board guarantee. An exhausted legal move set returns GAME_OVER, which the renderer handles as a terminal result.

## Evidence

The deterministic seed-42 full-game test used the production Rust game handler through an isolated HTTP server and the embedded JavaScript renderer simulation. It reached all 588 cells from three initial segments in 85,744 HTTP decisions, score 5,850, no collisions, terminal victory, and no remaining food. Each tick checked unique body occupancy. The full test took 365.76 seconds; all four live scenarios passed. The full-run case is now explicitly enabled with `ALR_FULL_SNAKE=1` and logs progress every 10,000 decisions, so routine integration runs do not repeat the lengthy validation unnecessarily. This changes test selection and logging only, not the validated policy or assertions.

## Checks

- `cargo test -p alr-cli --lib --locked`: 29 passed.
- `node --test scripts/test_playground_games.mjs`: 15 offline tests passed.
- `cargo test -p alr-cli --test playground_live_games --locked -- --ignored --nocapture`: four live Node scenarios passed before the full-run opt-in flag was added. Reproduce the full run with `ALR_FULL_SNAKE=1` in the environment.
- Clippy (CLI library and live integration target), Rustfmt, translation audit (578 candidates), and Git diff check passed.
- `cargo audit --no-fetch`: passed with three permitted maintenance warnings.

The result is a complete single-seed run, not a statistical guarantee for arbitrary human-controlled positions or all food sequences. The live test uses a JavaScript VM with canvas drawing suppressed for the full run, not a real browser. No semantic model, acceptance threshold, or resource optimization was changed.
