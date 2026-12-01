# Design Specification: Evolution of the ALR Quantitative Fortress

**Date:** September 27, 2026  
**Status:** Approved for Planning  
**Scope:** Complete SQLite Persistence, Hybrid Arena of 18 Strategies (12 Specialized + 6 Mutant Genetic), Agile Promotion Rule and 5 New Assertiveness Modules (BTC Filter, Volume Profile/POC, Parkinson Volatility, MTF Alignment and Online SGD Learner).

---

## 1. Overview and Objectives

The Autonomous Learning Runtime (ALR) has a high-frequency, low-latency quantitative engine running in sub-20 µs on local CPU for cryptocurrency and exchange trading.
This specification consolidates the robot's evolution to solve state loss between restarts, expand the simultaneous simulation ecosystem to 18 concurrent configurations with genetic algorithms, and raise the hit rate through 5 new institutional filters.

### Core Objectives
1. **Total Post-Restart Persistence**: No learning, weight, order history or promotion event is lost when the script closes (Ctrl+C, crash or shutdown).
2. **Hybrid Arena of 18 Strategies**: Simultaneous simulation of 12 core specialized profiles plus 6 evolutionary mutant clones in virtual $1,000 USD accounts.
3. **Agile Automatic Promotion (Option 2)**: Immediate promotion to real execution when any challenger reaches $\ge 5$ trades, Win Rate $\ge 50\%$ and PnL above the champion.
4. **5 High-Assertiveness Institutional Filters**:
   - `BtcMarketBetaGuard`: Blocks altcoin buys during Bitcoin dumps or weakness.
   - `PointOfControlEngine` (POC): Surgical TP and SL placement in high-volume-by-price zones.
   - `ParkinsonVolatilityFilter`: Detection of anomalous volatility regimes and illiquid markets.
   - `MultiTimeframeConfluence` (1m + 5m + 15m + 1h): Short-term validation aligned with the macro trend.
   - `OnlineSgdWeightLearner`: Continuous probabilistic weight updates via Logistic Regression with $L_2$ regularization.

---

## 2. Data Architecture & Persistence in SQLite (`alr_state.db`)

### 2.1 New Tables and Idempotent Migrations

```sql
-- 1. Permanent history of Arena promotions
CREATE TABLE IF NOT EXISTS trading_promotions (
    id TEXT PRIMARY KEY,
    timestamp INTEGER NOT NULL,
    old_champion_id TEXT NOT NULL,
    new_champion_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    is_manual INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

-- 2. Permanent state of the 18 Arena strategies
CREATE TABLE IF NOT EXISTS trading_arena_state (
    strategy_id TEXT PRIMARY KEY,
    is_champion INTEGER NOT NULL DEFAULT 0,
    virtual_balance REAL NOT NULL,
    initial_balance REAL NOT NULL DEFAULT 1000.0,
    total_trades INTEGER NOT NULL DEFAULT 0,
    wins INTEGER NOT NULL DEFAULT 0,
    losses INTEGER NOT NULL DEFAULT 0,
    win_rate_pct REAL NOT NULL DEFAULT 0.0,
    net_pnl_usd REAL NOT NULL DEFAULT 0.0,
    return_pct REAL NOT NULL DEFAULT 0.0,
    profit_factor REAL NOT NULL DEFAULT 1.0,
    gross_profit_usd REAL NOT NULL DEFAULT 0.0,
    gross_loss_usd REAL NOT NULL DEFAULT 0.0,
    max_drawdown_pct REAL NOT NULL DEFAULT 0.0,
    peak_balance_usd REAL NOT NULL DEFAULT 1000.0,
    sharpe_ratio REAL NOT NULL DEFAULT 0.0,
    factor_weights TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
```

### 2.2 Boot Restoration Cycle (`restore_open_positions_from_store`)
On robot restart:
1. `store.load_executions`: Restores the last 50 executions into `self.executions_log`.
2. `store.load_open_positions`: Restores positions in custody and recomputes cash and margins.
3. `store.load_learned_weights(&mut self.learner)`: Restores the `AdaptiveTradeLearner` confluence weights and synchronizes them across the 7 asset engines (`self.engines`).
4. `store.load_arena_state(&mut self.strategy_arena)`: Restores virtual balances, trades, metrics and weights of the 18 strategies.
5. `store.load_promotions()`: Loads the perpetual event history into `self.strategy_arena.promotion_history`.
6. Synchronizes the identified champion strategy with `self.promote_strategy(&champion_id)`.

---

## 3. Hybrid Arena of 18 Concurrent Strategies

### 3.1 Profile Portfolio

#### A. Trend Group (3 Specialized Strategies)
- `trend_supertrend_heavy`: Strict EMA9 > EMA21 > EMA50 alignment, positive Supertrend and ADX >= 25.
- `trend_macro_momentum`: Higher Timeframe momentum with MACD histogram acceleration.
- `trend_breakout_accelerator`: Expansion beyond the Donchian Channel with volume surge >= 1.8x confirmation.

#### B. Mean Reversion Group (3 Specialized Strategies)
- `mean_reversion_rsi_donchian`: Bullish RSI divergences with Donchian lower support.
- `mean_reversion_support_bounce`: Hammer patterns in oversold zones (< 35 RSI).
- `mean_reversion_contrarian_fear`: Contrarian entries during extreme market panic (Fear & Greed < 20).

#### C. Volatility & Compression Group (3 Specialized Strategies)
- `volatility_squeeze_scalper`: TTM Squeeze (Bollinger inside Keltner) with book imbalance.
- `volatility_bandwidth_expansion`: Rapid bandwidth expansion above 4.0% after consolidation.
- `volatility_atr_chandelier`: High-speed dynamic trailing stops based on short ATR multiples.

#### D. Institutional Flow & Book Group (3 Specialized Strategies)
- `institutional_vwap_mfi`: Volume-weighted average price (VWAP) with positive institutional money flow (MFI > 55).
- `institutional_obi_depth`: Net buying aggression in the order book (Order Book Imbalance > +0.20).
- `institutional_volume_profile`: Positioning relative to the Point of Control (POC) and Value Area (VA).

#### E. Evolutionary Genetic Group (6 Dynamic Mutant Clones)
- `genetic_challenger_alpha`, `beta`, `gamma`, `delta`, `epsilon`, `zeta`.
- **Stochastic Mutation Rule**: Every 50 candles, the 6 clones copy the weight base of the best strategies and apply controlled random variations ($\pm 10\%$ to $\pm 25\%$) on secondary factors, discovering fine adjustments and new equilibria.

### 3.2 Agile Automatic Promotion Rule
- **Evaluation Cycle**: Every 20 candles.
- **Condition**:
  $$\text{Trades} \ge 5 \quad \land \quad \text{Win Rate} \ge 50\% \quad \land \quad \text{Net PnL} > \text{Current Champion PnL}$$
- **Action**:
  1. Election of the new champion.
  2. Recording of the `PromotionEvent` in SQLite.
  3. Update of the real robot weights in `AdaptiveTradeLearner`.
  4. Notification dispatch to the API and web interface.

---

## 4. The 5 New Assertiveness-Boosting Features

### 4.1 Bitcoin Correlation Filter (`BtcMarketBetaGuard`)
- The engine continuously monitors the `BTC-USDT` asset.
- If BTC is in an abrupt decline ($< -1.2\%$ over the last hour or below the VWAP Lower Band), new altcoin buys (ETH, SOL, BNB, XRP, ADA, DOGE) are blocked with the penalty `hold_logits += 4.0` and the reason `"BTC_MARKET_DUMP_SHIELD"`.

### 4.2 Volume Profile & Point of Control (`PointOfControlEngine`)
- Splits the price range of the last 60 periods into 24 volume buckets.
- Computes the **POC (Point of Control)** and the upper/lower bounds of the **Value Area (VA)** corresponding to 70% of traded volume.
- Used to place Take-Profit 1 exactly at the POC and Stop-Loss below high-volume supports.

### 4.3 Parkinson Volatility Regime (`ParkinsonVolatilityFilter`)
- Deterministic computation based on High and Low extremes:
  $$\sigma_{\text{Parkinson}} = \sqrt{\frac{1}{4 \ln 2 \cdot N} \sum_{i=1}^N \left(\ln \frac{\text{High}_i}{\text{Low}_i}\right)^2}$$
- Blocks trading in very low volatility regimes (chop / illiquid market) and reduces Kelly leverage under extreme disordered volatility.

### 4.4 Concurrent Multi-Timeframe Alignment (MTF 1m + 5m + 15m + 1h)
- Real-time aggregation of klines across 4 timeframes.
- Buy authorization requires short-term momentum confirmation (1m/5m) with structural support in the medium term (15m/1h above the Ichimoku cloud or EMA-50).

### 4.5 Online Learning via Regularized Logistic Regression (SGD)
- Implements online stochastic gradient updates with $L_2$ regularization (Ridge):
  $$w_j \leftarrow w_j + \eta \cdot (y - \hat{p}) \cdot x_j - \lambda \cdot w_j$$
  Guaranteeing continuous weight calibration with no risk of overfitting.

---

## 5. REST API Endpoints & Web Interface

### 5.1 REST Endpoints (`trading_desk.rs`)
- `GET /api/v1/desk/strategy-arena`: Returns the complete state of the 18 strategies and the promotion history.
- `GET /api/v1/desk/promotion-history`: Returns every promotion event recorded in SQLite.
- `POST /api/v1/desk/run-backtest-90d`: Triggers the 90-day historical backtest simulating the 18 strategies.
- `POST /api/v1/desk/promote-strategy`: Promotes a specific strategy to Active Champion.
- `GET /api/v1/desk/trade-snapshot?id=...`: Retrieves the complete indicator snapshot for a trade.

### 5.2 Web Interface (`static/trading_desk.html`)
- Multi-Strategy Arena panel with a view of the 18 strategies (12 fixed + 6 genetic).
- Permanent promotion history table with `👑 ACTIVE CHAMPION` and `⚡ CHALLENGER` badges.
- Badges and metrics in the asset cockpit: `BTC Guard`, `POC`, `Value Area`, `Parkinson Volatility` and `MTF Alignment`.
- Per-trade audit modal (`#tradeSnapshotModal`) showing every indicator and weight of the entry.

---

## 6. Test Plan & Acceptance Criteria (Phase 39)

Create the suite `tests/phase39_quant_fortress_persistence_and_expansion_tests.rs` with 6 integration tests:
1. `test_sqlite_persistence_roundtrip_after_restart`: Complete persistence and restoration with no loss of weights or promotions.
2. `test_18_strategy_arena_simulation_and_adaptive_promotion`: Arena with 18 profiles and agile self-promotion (Option 2).
3. `test_btc_market_beta_guard_blocks_altcoins_during_btc_dump`: Blocking of altcoin buys during a BTC drop.
4. `test_volume_profile_poc_and_parkinson_volatility_calculation`: Exact mathematical computation of POC and Parkinson.
5. `test_online_logistic_sgd_weight_adaptation`: Stable weight convergence via online SGD.
6. `test_trading_desk_api_endpoints_promotions_and_18_strategies`: Validation of every HTTP REST endpoint.

### Success Criteria
- 100% of the tests passing in the Phase 39 suite and in all previous suites (`phase38`, `phase37`, `phase36`, `phase26`, `phase34`).
- `cargo fmt --check`: 100% formatted.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: Zero warnings.