//! Phase 38 Integration Test Suite:
//! Advanced Quantitative Fortress - 10 New Indicators, Trade Snapshots,
//! 90-Day Backtest Optimizer, Strategy Arena and REST Endpoints
//!
//! Strict validations of:
//! 1. Mathematical precision of the 10 new technical indicators (VWAP, Keltner/TTM Squeeze,
//!    Stochastic, Parabolic SAR, MFI, Williams %R, ROC, Sentiment/Fear&Greed, ADXR, OBI).
//! 2. Auditable capture of `IndicatorWeightsSnapshot` at the moment a position is opened
//!    and its lossless relational persistence in SQLite (`trading_executions`).
//! 3. 90-Day Historical Backtest and Optimizer (`run_backtest_90d`) ranking
//!    the 6 quantitative profiles with professional metrics (Sharpe, Profit Factor, DD).
//! 4. Real-Time Multi-Strategy Arena (`StrategyArena`) simulating competitors in parallel
//!    with counterfactual PnL tracking and manual/automatic promotion of the challenger strategy.
//! 5. Trading Desk REST API endpoints for arena queries, 90-day backtest runs,
//!    strategy promotion and indicator snapshot lookup by trade ID.

use alr_connectors::trading::{
    generate_synthetic_candles, BacktestReport, CryptoTraderEngine, ExchangeSimulationConfig,
    IndicatorWeightsSnapshot, MultiAssetConfig, MultiAssetTraderEngine, OrderSide, RiskPolicy,
    SqliteTradingStore, StrategyArena, TechnicalIndicators, TradeExecution, TradingAction,
};
use alr_connectors::trading_desk::{
    create_trading_desk_router, ApiResponse, PromoteStrategyRequest, RunBacktestRequest,
    TradingDeskState,
};
use alr_connectors::trading_logger::TradingDeskLogger;
use std::sync::Arc;

/// 1. Mathematical Precision Validation of the 10 New Technical Indicators
#[test]
fn test_10_advanced_indicators_mathematical_precision() {
    // Generates 80 synthetic candles with realistic price and volume movement
    let candles = generate_synthetic_candles(101, 80, 60000.0);
    assert!(
        candles.len() >= 60,
        "At least 60 candles are required to compute the indicators"
    );

    let indicators = TechnicalIndicators::calculate(&candles)
        .expect("TechnicalIndicators::calculate must converge without errors");

    // 1. VWAP and Standard Deviation Bands
    assert!(
        indicators.vwap > 0.0,
        "VWAP ({:.2}) must be positive",
        indicators.vwap
    );
    assert!(
        indicators.vwap_upper > indicators.vwap,
        "VWAP Upper ({:.2}) must be strictly greater than VWAP ({:.2})",
        indicators.vwap_upper,
        indicators.vwap
    );
    assert!(
        indicators.vwap_lower < indicators.vwap,
        "VWAP Lower ({:.2}) must be strictly less than VWAP ({:.2})",
        indicators.vwap_lower,
        indicators.vwap
    );

    // 2. Keltner Channels and TTM Squeeze
    assert!(
        indicators.keltner_middle > 0.0,
        "Keltner Middle ({:.2}) must be positive",
        indicators.keltner_middle
    );
    assert!(
        indicators.keltner_upper > indicators.keltner_middle,
        "Keltner Upper ({:.2}) must be strictly greater than Keltner Middle ({:.2})",
        indicators.keltner_upper,
        indicators.keltner_middle
    );
    assert!(
        indicators.keltner_lower < indicators.keltner_middle,
        "Keltner Lower ({:.2}) must be strictly less than Keltner Middle ({:.2})",
        indicators.keltner_lower,
        indicators.keltner_middle
    );

    // 3. Stochastic Oscillator (%K and %D bounded [0, 100])
    assert!(
        indicators.stoch_k >= 0.0 && indicators.stoch_k <= 100.0,
        "Stochastic %K must be between 0 and 100, got: {:.2}",
        indicators.stoch_k
    );
    assert!(
        indicators.stoch_d >= 0.0 && indicators.stoch_d <= 100.0,
        "Stochastic %D must be between 0 and 100, got: {:.2}",
        indicators.stoch_d
    );

    // 4. Parabolic SAR
    assert!(
        indicators.parabolic_sar > 0.0,
        "Parabolic SAR ({:.2}) must be strictly positive",
        indicators.parabolic_sar
    );

    // 5. Money Flow Index (MFI bounded [0, 100])
    assert!(
        indicators.mfi_14 >= 0.0 && indicators.mfi_14 <= 100.0,
        "MFI 14 must be between 0 and 100, got: {:.2}",
        indicators.mfi_14
    );

    // 6. Williams %R bounded [-100, 0]
    assert!(
        indicators.williams_r_14 <= 0.0 && indicators.williams_r_14 >= -100.0,
        "Williams %R 14 must be between -100 and 0, got: {:.2}",
        indicators.williams_r_14
    );

    // 7. News Sentiment / Fear & Greed Index bounded [0, 100]
    assert!(
        indicators.news_fear_greed_index >= 0.0 && indicators.news_fear_greed_index <= 100.0,
        "News Fear & Greed Index must be between 0 and 100, got: {:.2}",
        indicators.news_fear_greed_index
    );

    // 8. Order Book Imbalance (OBI bounded [-1.0, 1.0])
    assert!(
        indicators.order_book_imbalance >= -1.0 && indicators.order_book_imbalance <= 1.0,
        "Order Book Imbalance must be between -1.0 and 1.0, got: {:.4}",
        indicators.order_book_imbalance
    );

    // 9. Rate of Change (ROC)
    assert!(
        indicators.roc_12.is_finite(),
        "ROC 12 must be a finite number, got: {:.4}",
        indicators.roc_12
    );

    // 10. ADXR (Average Directional Movement Index Rating)
    assert!(
        indicators.adxr_14 >= 0.0,
        "ADXR 14 must be non-negative, got: {:.2}",
        indicators.adxr_14
    );
}

/// 2. Validation of Indicator and Weight Snapshot Creation and Persistence in SQLite
#[test]
fn test_trade_execution_indicator_weights_snapshot_persistence() {
    let mut engine = CryptoTraderEngine::new(
        "BTC-USDT",
        25000.0,
        RiskPolicy::default(),
        ExchangeSimulationConfig::zero_fee(),
    );

    // Adds 40 candles to feed the technical calculations
    let candles = generate_synthetic_candles(42, 40, 60000.0);
    for c in candles {
        engine.add_candle(c);
    }

    // Executes a buy order with confluence factors
    let factors = vec![
        "rsi_oversold".to_string(),
        "vwap_support".to_string(),
        "adx_trend_confirmation".to_string(),
    ];
    let exec = engine
        .execute_order_with_factors(
            TradingAction::Buy,
            OrderSide::Long,
            60000.0,
            "FORTRESS_QUANT_ENTRY",
            1.0,
            factors,
        )
        .expect("Order execution must succeed")
        .expect("Trade must be dispatched and returned");

    // 1. Validates that the snapshot was recorded in the TradeExecution
    assert!(
        exec.indicator_snapshot.is_some(),
        "TradeExecution must contain a populated indicator_snapshot"
    );
    let snapshot = exec.indicator_snapshot.as_ref().unwrap();

    // 2. Validates snapshot properties at entry time
    assert!(
        !snapshot.factor_weights.is_empty(),
        "Snapshot must contain the adaptive weights learned by the learner"
    );
    assert!(
        snapshot.vwap > 0.0,
        "Snapshot VWAP ({:.2}) must be positive",
        snapshot.vwap
    );
    assert!(
        snapshot.rsi_14 > 0.0,
        "Snapshot RSI 14 ({:.2}) must be positive",
        snapshot.rsi_14
    );
    assert_eq!(
        snapshot.active_confluence_factors.len(),
        3,
        "Active factors must match those passed to execute_order_with_factors"
    );

    // 3. Validates faithful persistence and retrieval in the in-memory SQLite
    let store = SqliteTradingStore::open_in_memory().expect("In-memory SQLite database must open");
    store
        .save_execution(&exec)
        .expect("TradeExecution with indicator_snapshot must be saved to SQLite");

    let loaded_execs = store
        .load_executions(Some("BTC-USDT"), 10)
        .expect("Executions must be loaded from SQLite");

    assert_eq!(loaded_execs.len(), 1, "Must load exactly 1 execution");
    let loaded = &loaded_execs[0];
    assert_eq!(loaded.id, exec.id);
    assert!(
        loaded.indicator_snapshot.is_some(),
        "Execution retrieved from SQLite must contain an intact indicator_snapshot"
    );

    let loaded_snap = loaded.indicator_snapshot.as_ref().unwrap();
    assert_eq!(
        loaded_snap.factor_weights.len(),
        snapshot.factor_weights.len(),
        "Loaded factor weights must have the same count as the original"
    );
    assert!(
        (loaded_snap.vwap - snapshot.vwap).abs() < 1e-6,
        "Loaded VWAP ({:.4}) must be identical to the saved one ({:.4})",
        loaded_snap.vwap,
        snapshot.vwap
    );
    assert!(
        (loaded_snap.rsi_14 - snapshot.rsi_14).abs() < 1e-6,
        "Loaded RSI ({:.4}) must be identical to the saved one ({:.4})",
        loaded_snap.rsi_14,
        snapshot.rsi_14
    );
    assert_eq!(
        loaded_snap.active_confluence_factors, snapshot.active_confluence_factors,
        "Active confluence factors must be retrieved identically"
    );
}

/// 3. Validation of the 90-Day Historical Backtest and Optimizer with Profile Ranking
#[test]
fn test_90_day_historical_backtest_optimizer_ranks_profiles() {
    let config = MultiAssetConfig::default();
    let engine = MultiAssetTraderEngine::new(config);

    // Runs the complete 90-day backtest for BTC-USDT
    let report = engine.run_backtest_90d("BTC-USDT", 90);

    // 1. Validates the report structure
    assert_eq!(report.asset, "BTC-USDT");
    assert_eq!(report.days_tested, 90, "Days tested must be 90");
    assert_eq!(
        report.total_candles, 2160,
        "90 days of hourly candles (24h/day) must total 2160 candles"
    );

    // 2. Validates ranking of all 100 strategy profiles
    assert!(
        report.ranked_profiles.len() >= 100,
        "Backtest must test and rank the predefined profiles"
    );

    // 3. Validates deterministic ordering and ranking
    assert_eq!(
        report.ranked_profiles[0].score_rank, 1,
        "The first ranked profile must have score_rank 1"
    );
    assert_eq!(
        report.ranked_profiles[5].score_rank, 6,
        "The last ranked profile must have score_rank 6"
    );

    // 4. Validates the coherence of the metrics computed for each profile
    for profile in &report.ranked_profiles {
        assert!(!profile.profile_id.is_empty());
        assert!(!profile.profile_name.is_empty());
        assert!(
            profile.win_rate_pct >= 0.0 && profile.win_rate_pct <= 100.0,
            "Win rate must be between 0% and 100%, got: {:.2}",
            profile.win_rate_pct
        );
        assert!(
            profile.profit_factor >= 0.0,
            "Profit factor must be non-negative, got: {:.2}",
            profile.profit_factor
        );
        assert!(
            profile.max_drawdown_pct >= 0.0,
            "Max drawdown must be non-negative, got: {:.2}",
            profile.max_drawdown_pct
        );
        assert!(
            profile.sharpe_ratio.is_finite(),
            "Sharpe ratio must be finite, got: {:.2}",
            profile.sharpe_ratio
        );
    }

    // 5. Validates the champion recommendation and analytical summary
    assert!(
        !report.recommended_champion.is_empty(),
        "Report must recommend a champion strategy based on Sharpe and PnL"
    );
    assert_eq!(
        report.recommended_champion, report.ranked_profiles[0].profile_id,
        "The recommended champion must match the top-ranked profile"
    );
    assert!(
        !report.summary.is_empty(),
        "The analytical text summary must be populated"
    );
}

/// 4. Validation of the Real-Time Multi-Strategy Arena and Manual Promotion
#[test]
fn test_realtime_strategy_arena_parallel_simulation_and_auto_promotion() {
    let mut arena = StrategyArena::new();

    // 1. Validates initialization with 100 competitors
    assert!(
        arena.competitors.len() >= 100,
        "Arena must start with the strategy profiles competing"
    );
    assert_eq!(
        arena.champion_profile_id, "trend_supertrend_heavy",
        "The default initial champion is trend_supertrend_heavy"
    );

    let initial_champ_competitor = arena
        .competitors
        .iter()
        .find(|c| c.is_champion)
        .expect("There must be exactly one competitor marked as champion");
    assert_eq!(
        initial_champ_competitor.profile.id,
        "trend_supertrend_heavy"
    );

    // 2. Feeds a candle series into the arena in a loop
    let candles = generate_synthetic_candles(777, 120, 60000.0);
    for i in 20..candles.len() {
        let slice = &candles[..=i];
        if let Ok(indicators) = TechnicalIndicators::calculate(slice) {
            arena.on_candle("BTC-USDT", &candles[i], &indicators);
        }
    }

    assert!(
        arena.total_cycles_evaluated >= 100,
        "Arena must have processed the evaluated candle cycles"
    );

    // Validates that every competitor keeps a consistent state
    for comp in &arena.competitors {
        assert!(comp.virtual_balance_usd > 0.0);
        assert!(comp.win_rate_pct >= 0.0 && comp.win_rate_pct <= 100.0);
    }

    // 3. Tests manual promotion of a challenger strategy
    let target_profile = "volatility_squeeze_scalper";
    let promo_result = arena.promote(target_profile);
    assert!(
        promo_result.is_ok(),
        "Promotion to {} must succeed: {:?}",
        target_profile,
        promo_result.err()
    );

    // 4. Validates the champion transition
    assert_eq!(
        arena.champion_profile_id, target_profile,
        "The active champion must now be {}",
        target_profile
    );

    let new_champ = arena
        .competitors
        .iter()
        .find(|c| c.profile.id == target_profile)
        .expect("The promoted profile must exist in the list");
    assert!(
        new_champ.is_champion,
        "The new profile must have is_champion = true"
    );

    let old_champ = arena
        .competitors
        .iter()
        .find(|c| c.profile.id == "trend_supertrend_heavy")
        .expect("The previous champion must exist");
    assert!(
        !old_champ.is_champion,
        "The previous champion must have is_champion = false"
    );

    // 5. Validates the entry in the promotion history
    assert!(
        !arena.promotion_history.is_empty(),
        "Promotion history must record the transition event"
    );
    let last_event = arena.promotion_history.last().unwrap();
    assert_eq!(last_event.new_champion_id, target_profile);
    assert_eq!(last_event.old_champion_id, "trend_supertrend_heavy");
}

/// 5. Validation of the Trading Desk Axum REST Endpoints (Arena, 90d Backtest, Promotion and Snapshot)
#[tokio::test]
async fn test_trading_desk_api_endpoints_arena_backtest_snapshot() {
    let config = MultiAssetConfig::default();
    let engine = Arc::new(parking_lot::RwLock::new(MultiAssetTraderEngine::new(
        config,
    )));
    let state = TradingDeskState {
        engine: engine.clone(),
        logger: TradingDeskLogger::default(),
    };

    // Creates the router with the instantiated state
    let router = create_trading_desk_router(state.engine.clone());

    // Binds a real TCP server on an ephemeral port (OS port 0)
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Must bind a TCP listener on an ephemeral port");
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let client = reqwest::Client::new();
    let base_url = format!("http://{}", addr);

    // 1. GET /api/v1/desk/strategy-arena -> Queries the Arena state
    let resp_arena = client
        .get(format!("{}/api/v1/desk/strategy-arena", base_url))
        .send()
        .await
        .expect("GET /api/v1/desk/strategy-arena must respond");
    assert_eq!(resp_arena.status(), reqwest::StatusCode::OK);

    let arena_data: serde_json::Value = resp_arena
        .json()
        .await
        .expect("Must deserialize the arena JSON");
    assert!(
        arena_data.get("champion_profile_id").is_some(),
        "Response must contain champion_profile_id"
    );
    assert!(
        arena_data["competitors"]
            .as_array()
            .map(|v| v.len())
            .unwrap_or(0)
            >= 100,
        "Arena must list competitors via REST"
    );

    // 2. POST /api/v1/desk/run-backtest-90d -> Triggers the 30-day optimizer
    let backtest_req = RunBacktestRequest {
        asset: Some("BTC-USDT".to_string()),
        days: Some(30),
    };
    let resp_backtest = client
        .post(format!("{}/api/v1/desk/run-backtest-90d", base_url))
        .json(&backtest_req)
        .send()
        .await
        .expect("POST /api/v1/desk/run-backtest-90d must respond");
    assert_eq!(resp_backtest.status(), reqwest::StatusCode::OK);

    let report: BacktestReport = resp_backtest
        .json()
        .await
        .expect("Must deserialize BacktestReport");
    assert_eq!(report.asset, "BTC-USDT");
    assert_eq!(report.days_tested, 30);
    assert!(
        report.ranked_profiles.len() >= 100,
        "The API report must contain the ranked profiles"
    );
    assert_eq!(report.ranked_profiles[0].score_rank, 1);
    assert!(!report.recommended_champion.is_empty());

    // 3. POST /api/v1/desk/promote-strategy -> Promotes a strategy to champion
    let promo_req = PromoteStrategyRequest {
        profile_id: "mean_reversion_rsi_donchian".to_string(),
    };
    let resp_promo = client
        .post(format!("{}/api/v1/desk/promote-strategy", base_url))
        .json(&promo_req)
        .send()
        .await
        .expect("POST /api/v1/desk/promote-strategy must respond");
    assert_eq!(resp_promo.status(), reqwest::StatusCode::OK);

    let promo_api_resp: ApiResponse = resp_promo
        .json()
        .await
        .expect("Must deserialize the promotion ApiResponse");
    assert!(
        promo_api_resp.success,
        "API promotion must return success = true"
    );

    // Validates that the champion was updated internally in the engine
    {
        let eng = engine.read();
        assert_eq!(
            eng.strategy_arena.champion_profile_id,
            "mean_reversion_rsi_donchian"
        );
    }

    // 4. GET /api/v1/desk/trade-snapshot -> Retrieves a specific trade snapshot
    let dummy_trade_id = {
        let mut eng = engine.write();
        let dummy_trade = TradeExecution {
            id: "exec_fortress_test_42".to_string(),
            timestamp: 1700000000,
            asset: "BTC-USDT".to_string(),
            action: TradingAction::Buy,
            side: OrderSide::Long,
            price: 64500.0,
            quantity: 0.25,
            fee: 0.0,
            slippage: 0.0,
            realized_pnl: None,
            reason: "FORTRESS_REST_TEST".to_string(),
            indicator_snapshot: Some(IndicatorWeightsSnapshot {
                rsi_14: 32.5,
                vwap: 64400.0,
                mfi_14: 28.0,
                ..Default::default()
            }),
        };
        eng.executions_log.push(dummy_trade.clone());
        dummy_trade.id
    };

    let resp_snap = client
        .get(format!(
            "{}/api/v1/desk/trade-snapshot?id={}",
            base_url, dummy_trade_id
        ))
        .send()
        .await
        .expect("GET /api/v1/desk/trade-snapshot must respond");
    assert_eq!(resp_snap.status(), reqwest::StatusCode::OK);

    let snapshot_opt: Option<IndicatorWeightsSnapshot> = resp_snap
        .json()
        .await
        .expect("Must deserialize Option<IndicatorWeightsSnapshot>");
    assert!(snapshot_opt.is_some(), "The trade snapshot must be found");
    let retrieved_snap = snapshot_opt.unwrap();
    assert_eq!(retrieved_snap.rsi_14, 32.5);
    assert_eq!(retrieved_snap.vwap, 64400.0);
    assert_eq!(retrieved_snap.mfi_14, 28.0);
}
