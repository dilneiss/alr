# Implementation Plan: Evolution of the ALR Quantitative Fortress

- **Goal:** Implement definitive SQLite persistence (eliminating post-restart learning loss), expand the Arena to 18 simultaneous strategies (12 specialized + 6 mutant genetic) with agile promotion, integrate 5 advanced assertiveness modules (BTC Filter, Volume Profile/POC, Parkinson Volatility, MTF Alignment and Online SGD Learner), update the web interface with promotion history and validate with the Phase 39 test suite.
- **Architecture:** Rust Cargo Workspace (crates `alr-connectors`, `alr-cli`, `alr-agent`), Axum REST Server (`trading_desk.rs`), SQLite WAL (`SqliteTradingStore`) and Web Dashboard (`static/trading_desk.html`).
- **Tech Stack:** Rust 2021, Axum 0.7, Tokio, Rusqlite bundled, Serde JSON, Vanilla JS / Tailwind CSS.
- **Baseline/Authority Refs:** `docs/superpowers/specs/2026-09-27-quant-fortress-evolution-design.md`, `crates/alr-connectors/src/trading.rs`, `crates/alr-connectors/src/trading_desk.rs`, `static/trading_desk.html`.
- **Compatibility Boundary:** Backward-compatible with the existing SQLite database (`alr_state.db` via idempotent `ALTER TABLE` / `CREATE TABLE IF NOT EXISTS` migrations), compatible with the existing trading endpoints, zero clippy warnings.
- **TDD Route:**
  - Mode: auto
  - Decision: light
  - Strict authority: not applicable
  - Test posture: post-change regression & integration suite (Phase 39)
  - Reason: Quantitative system with multiple components coupled to market data and SQLite persistence.
  - Verification: `cargo test --test phase39_quant_fortress_persistence_and_expansion_tests` and related suites.

---

## File Mapping

| File | Role in the Change |
|---|---|
| `crates/alr-connectors/src/trading.rs` | SQLite tables, arena/promotion persistence, portfolio of 18 strategies, genetic mutation, 5 new quantitative filters. |
| `crates/alr-connectors/src/trading_desk.rs` | New REST endpoints (`GET /api/v1/desk/promotion-history`, exposure of the 18 strategies, POC and BTC Guard). |
| `static/trading_desk.html` | Web interface with perpetual promotion history, category filters for the 18 strategies and BTC Guard / POC / Parkinson telemetry. |
| `tests/phase39_quant_fortress_persistence_and_expansion_tests.rs` | Automated test suite with 6 Phase 39 integration scenarios. |
| `crates/alr-cli/Cargo.toml` | Registration of the new test binary `phase39_quant_fortress_persistence_and_expansion_tests`. |
| `README.md` | Update of the formal documentation with the new capabilities and test total. |

---

## Task 1: Definitive SQLite Persistence (`trading_promotions` and `trading_arena_state`)

### Description and Motivation
Currently the `restore_open_positions_from_store` method does not call `load_learned_weights`, and the `StrategyArena` (together with the promotion history) lives only in RAM. When the process restarts, all weight learning and arena progress are lost.

### Execution Steps
1. In `crates/alr-connectors/src/trading.rs`, inside `SqliteTradingStore::run_migrations`:
   - Add creation of the `trading_promotions` and `trading_arena_state` tables.
2. In `SqliteTradingStore`, implement:
   - `pub fn save_promotion(&self, event: &PromotionEvent) -> Result<()>`
   - `pub fn load_promotions(&self, limit: usize) -> Result<Vec<PromotionEvent>>`
   - `pub fn save_arena_state(&self, arena: &StrategyArena) -> Result<()>`
   - `pub fn load_arena_state(&self, arena: &mut StrategyArena) -> Result<()>`
3. In `MultiAssetTraderEngine::restore_open_positions_from_store`:
   - Call `store.load_learned_weights(&mut self.learner)` and replicate it across all 7 engines (`self.engines`).
   - Call `store.load_arena_state(&mut self.strategy_arena)`.
   - Call `store.load_promotions()` and populate `self.strategy_arena.promotion_history`.
   - Ensure the restored champion immediately injects its weights into the real robot.

### Verification
Run a roundtrip script testing writing, restarting and fully reading back from SQLite.

---

## Task 2: Expanding the Arena to 18 Strategies and Agile Promotion (Option 2)

### Description and Motivation
Expand the arena from 6 to 18 simultaneous profiles (12 core profiles spread across 4 market classes + 6 evolutionary mutant clones) operating on virtual micro-accounts with a base balance of $1,000 USD and the agile promotion rule (>= 5 trades, >= 50% Win Rate and PnL > Champion).

### Execution Steps
1. In `StrategyProfile::default_profiles()`:
   - Add the 12 core profiles:
     - Trend: `trend_supertrend_heavy`, `trend_macro_momentum`, `trend_breakout_accelerator`.
     - Reversion: `mean_reversion_rsi_donchian`, `mean_reversion_support_bounce`, `mean_reversion_contrarian_fear`.
     - Volatility: `volatility_squeeze_scalper`, `volatility_bandwidth_expansion`, `volatility_atr_chandelier`.
     - Institutional: `institutional_vwap_mfi`, `institutional_obi_depth`, `institutional_volume_profile`.
   - Add the 6 mutant clones:
     - `genetic_challenger_alpha`, `beta`, `gamma`, `delta`, `epsilon`, `zeta`.
2. Implement periodic genetic mutation in `StrategyArena::on_candle`:
   - Every 50 candles, the 6 genetic clones inherit the weight base of the best strategies and apply controlled stochastic variations ($\pm 10\%$ to $\pm 25\%$) on secondary factors.
3. Update the promotion rule in `StrategyArena::evaluate_promotion`:
   - Require `comp.total_trades >= 5`, `comp.win_rate_pct >= 50.0` and `comp.net_pnl_usd > champ_pnl`.
   - On promotion, save the event automatically into `trading_promotions` through `store`.

### Verification
Feed synthetic klines and assert that all 18 profiles track balances, mutate weights and promote eligible challengers.

---

## Task 3: Integration of the 5 New Assertiveness Modules

### Description and Motivation
Raise the hit odds of every trade with advanced filters that protect against systemic drops, place targets in real liquidity and calibrate weights through stochastic learning.

### Execution Steps
1. **BTC Correlation Filter (`BtcMarketBetaGuard`)**:
   - In `MultiAssetTraderEngine::evaluate_decision` or `CryptoTraderEngine`: check the `BTC-USDT` state.
   - If BTC is in a severe decline ($< -1.2\%$ in 1 hour or below the VWAP Lower Band), add `hold_logits += 4.0` with the factor `"BTC_MARKET_DUMP_SHIELD"`.
2. **Volume Profile & Point of Control (`PointOfControlEngine`)**:
   - In `TechnicalIndicators`: add computation of the POC (Point of Control) and Value Area bounds (70% of volume) across 24 price buckets.
   - Place TP1 at the POC and SL below the POC.
3. **Parkinson Volatility (`ParkinsonVolatilityFilter`)**:
   - Implement the mathematical Parkinson computation $\sigma_{\text{Parkinson}}$ over the High/Low range of the last 20 periods.
   - Block entries in near-zero volatility regimes (dead market) and reduce exposure during disordered spikes.
4. **Multi-Timeframe Alignment (MTF 1m + 5m + 15m + 1h)**:
   - Keep candle aggregation structures across 4 timeframes.
   - Score entries only with fast momentum confluence (1m/5m) plus slow structural support (15m/1h).
5. **Online Learning via Regularized Logistic Regression (SGD)**:
   - Add an online weight update routine to `AdaptiveTradeLearner` using stochastic gradient with Ridge ($L_2$) penalization.

### Verification
Unit test the mathematical computations of POC, Parkinson, MTF and SGD, and the blocking of altcoin buys during a BTC drop.

---

## Task 4: Updating the REST Endpoints in `trading_desk.rs`

### Execution Steps
1. Add the `GET /api/v1/desk/promotion-history` endpoint:
   - Returns the full list of promotion events sorted descending by timestamp.
2. Update `GET /api/v1/desk/strategy-arena`:
   - Return the state of the 18 strategies and explicitly indicate which one is the active champion.
3. Update `GET /api/v1/desk/status`:
   - Include `BtcMarketBetaGuard` telemetry (safe/alert/blocked status) and POC data for the assets.

### Verification
Fire curl/reqwest HTTP requests against the endpoints and validate the structured JSON response.

---

## Task 5: Updating the Web Interface in `static/trading_desk.html`

### Execution Steps
1. In the `#arena-section` panel:
   - Render a table with the 18 strategies and add filter tabs/pills (`All`, `Trend`, `Reversion`, `Volatility`, `Institutional`, `Genetic`).
   - Add a permanent promotion history table with `👑 ACTIVE CHAMPION` and `⚡ CHALLENGER` badges.
2. In the asset cockpit and the `#tradeSnapshotModal` modal:
   - Add a visual **BTC Protection** badge (`🛡️ BTC Guard`).
   - Display **POC / Value Area** and **Parkinson Volatility** metrics.
   - Display the **Multi-Timeframe (1m, 5m, 15m, 1h)** confluence traffic light.

### Verification
Open the cockpit in a headless browser and check for absence of console errors and correct rendering of the new panels.

---

## Task 6: Creating the Phase 39 Test Suite and Final Validation

### Execution Steps
1. Create `tests/phase39_quant_fortress_persistence_and_expansion_tests.rs`:
   - Test 1: `test_sqlite_persistence_roundtrip_after_restart`.
   - Test 2: `test_18_strategy_arena_simulation_and_adaptive_promotion`.
   - Test 3: `test_btc_market_beta_guard_blocks_altcoins_during_btc_dump`.
   - Test 4: `test_volume_profile_poc_and_parkinson_volatility_calculation`.
   - Test 5: `test_online_logistic_sgd_weight_adaptation`.
   - Test 6: `test_trading_desk_api_endpoints_promotions_and_18_strategies`.
2. Register the test in `crates/alr-cli/Cargo.toml`.
3. Run the complete validation suite:
   - `cargo test --test phase39_quant_fortress_persistence_and_expansion_tests`
   - `cargo test --test phase38_advanced_quant_fortress_tests`
   - `cargo test --test phase37_ichimoku_and_advanced_intelligence_tests`
   - `cargo test --test phase36_adaptive_trader_enhancements_tests`
   - `cargo test --test phase26_multi_asset_trading_desk_tests`
   - `cargo fmt --check`
   - `cargo clippy --workspace --all-targets --all-features -- -D warnings`
4. Update `README.md` with the new capabilities, test total and usage instructions.