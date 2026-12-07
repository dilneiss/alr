# Playground game lifecycle and English UI

## Changes

- English-only game controls, titles, canvas messages and menu metadata; removed the general language selector and the grounded-decisions language toggle. The legacy English dictionary remains available for other views and deliberately multilingual inputs remain supported.
- Removed speed controls, retained per-game tick timing, made automatic retry opt-in and centralized terminal results, cancellation of delayed restarts and stale engine-response handling.
- All eight games declare their terminal results. Pong preserves points until a seven-point match ends. Blackjack advances hands without resetting chips. FPS target practice ends at ten eliminations or ammunition exhaustion (30 shots).
- Added deterministic Node lifecycle tests and an optional real Chromium rendering smoke test using local API fixtures.

## Validation

- English dictionary coverage audit: 578 candidate strings covered.
- Deterministic game lifecycle tests: 10 passed.
- Chromium smoke: all eight games rendered, including real WebGL; no speed selector; English enforced despite a Portuguese language preference; Pong final score retained. The initial static UI accent audit only reported the English sentence containing the proper name Bézier.
- Rust game API tests: all three passed.

## Scope and limitations

The browser smoke uses local API fixtures rather than full autonomous matches against a live Rust server. Non-game dynamic paths have not all been exhaustively exercised. Existing Portuguese evidence examples are retained as model inputs, not as interface translations. No semantic model changes, dependency changes or resource optimizations were made in this round.
