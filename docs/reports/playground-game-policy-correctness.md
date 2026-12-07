# Playground game policy correctness

## Reproduced defects and corrections

- Pong: the previous policy chased the current vertical ball coordinate even when the reflected trajectory would cross the paddle elsewhere. The policy now predicts the discrete crossing tick and folds the vertical trajectory at the arena boundaries. Both paddle actions and predicted interception coordinates are returned by the Rust engine.
- FPS: the API previously returned screen-space aim coordinates that the renderer ignored. It now returns world-derived yaw and pitch, which the renderer converts to Three.js camera orientation. A shot requires a forward ray intersecting the selected target sphere instead of a fixed screen-space tolerance, and ammunition exhaustion produces STAY. The renderer applies the action before moving targets.
- Tetris: the previous search returned a default placement even when all candidates collided. It now returns GAME_OVER without a fabricated placement, rejects malformed piece shapes, and searches from the actual current row. The renderer rejects colliding plans without moving or locking the piece.

## Local validation

- Three Rust regression tests failed before implementation and passed after the correction.
- `cargo test -p alr-cli --lib --locked`: 21 passed.
- `node --test scripts/test_playground_games.mjs`: 13 passed.
- `node scripts/smoke_playground_browser.mjs`: all eight games rendered in Chromium, including WebGL, with retained Pong final score and English controls.
- `node scripts/i18n_audit.mjs --check`: 578 legacy static text candidates covered.
- `cargo audit --no-fetch`: passed with three allowed unmaintained-dependency warnings, using cached advisories.
- `cargo clippy -p alr-cli --lib --locked -- -D warnings` and `cargo fmt --all -- --check`: passed.

## Limits

The browser smoke uses fixture API responses; it is not an extended autonomous match against the live Rust server. Pong interception assumes the renderer's current bounded per-tick ball physics. Tetris validates destination occupancy but does not yet search a complete legal sequence of movement and rotations from the current column. FPS targeting is a simplified arena policy, not a general occlusion-aware renderer. No scientific semantic gate, learned model, dependency, or resource budget was changed.
