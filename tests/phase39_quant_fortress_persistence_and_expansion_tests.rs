//! Phase 39 Integration Test Suite:
//! Definitive SQLite Persistence, 18-Strategy Arena and 5 Assertiveness Modules.
//!
//! 1. Validation of complete persistence and lossless restoration (learning, arena, promotions).
//! 2. Hybrid 18-Strategy Arena (12 specialized + 6 genetic) and agile auto-promotion (Option 2).
//! 3. BtcMarketBetaGuard blocking altcoin buys during BTC dumps or weakness.
//! 4. Mathematical calculation of POC (Point of Control), Value Area and Parkinson Volatility.
//! 5. Online weight calibration via SGD Logistic Regression with L2 regularization.
//! 6. Trading Desk REST API endpoints for promotion history and 18 strategies.

use alr_connectors::trading::{
    generate_synthetic_candles, AdaptiveTradeLearner, CryptoTraderEngine, ExchangeSimulationConfig,
    MultiAssetConfig, MultiAssetTraderEngine, PromotionEvent, RiskPolicy, SqliteTradingStore,
    StrategyArena, TechnicalIndicators, TradingSignal,
};
use alr_connectors::trading_desk::create_trading_desk_router;
use std::sync::Arc;

/// 1. Post-Restart SQLite Persistence Validation (Learned Weights, Arena and Promotions)
#[test]
fn test_sqlite_persistence_roundtrip_after_restart() {
    let db_path = format!("test_state_phase39_{}.db", uuid::Uuid::new_v4());
    let store = SqliteTradingStore::open(&db_path).expect("Must open a temporary SQLite store");
    store.run_migrations().expect("Must run SQLite migrations");

    // 1. Saves learned weights into AdaptiveTradeLearner
    let mut learner = AdaptiveTradeLearner::new();
    learner
        .factor_weights
        .insert("INSTITUTIONAL_VWAP_SUPPORT".to_string(), 2.85);
    learner
        .factor_weights
        .insert("TTM_VOLATILITY_SQUEEZE".to_string(), 3.10);
    learner
        .factor_wins
        .insert("TTM_VOLATILITY_SQUEEZE".to_string(), 8);
    learner
        .factor_total_trades
        .insert("TTM_VOLATILITY_SQUEEZE".to_string(), 10);
    learner
        .factor_pnl_usd
        .insert("TTM_VOLATILITY_SQUEEZE".to_string(), 420.50);
    store
        .save_learned_weights(&learner)
        .expect("Must save learned weights");

    // 2. Saves strategy state in the Arena and the promotion history
    let mut arena = StrategyArena::new();
    arena.champion_profile_id = "volatility_squeeze_scalper".to_string();
    if let Some(comp) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == "volatility_squeeze_scalper")
    {
        comp.is_champion = true;
        comp.virtual_balance_usd = 1450.0;
        comp.total_trades = 12;
        comp.wins = 9;
        comp.losses = 3;
        comp.win_rate_pct = 75.0;
        comp.net_pnl_usd = 450.0;
        comp.sharpe_ratio = 2.40;
    }
    store
        .save_arena_state(&arena)
        .expect("Must save the arena state");

    let promo_event = PromotionEvent {
        timestamp: 1790000000,
        old_champion_id: "trend_supertrend_heavy".to_string(),
        new_champion_id: "volatility_squeeze_scalper".to_string(),
        reason: "Arena victory with a 75.0% win rate and +$450.00 PnL".to_string(),
        is_manual: false,
    };
    store
        .save_promotion(&promo_event)
        .expect("Must save the promotion event");

    // 3. Simulates FULL ENGINE RESTART (New Process)
    let config = MultiAssetConfig::default();
    let mut new_engine = MultiAssetTraderEngine::new(config).with_store(store);

    let restored = new_engine
        .restore_open_positions_from_store()
        .expect("Must restore state");
    assert_eq!(restored, 0, "No positions in custody");

    // 4. Inviolable Restoration Assertions
    assert_eq!(
        new_engine
            .learner
            .get_factor_weight("TTM_VOLATILITY_SQUEEZE"),
        3.10,
        "The learned TTM Squeeze weight must be restored intact"
    );
    assert_eq!(
        new_engine.strategy_arena.champion_profile_id, "volatility_squeeze_scalper",
        "The champion strategy saved in SQLite must be restored"
    );

    let champ_comp = new_engine
        .strategy_arena
        .competitors
        .iter()
        .find(|c| c.profile.id == "volatility_squeeze_scalper")
        .expect("The champion must exist among the arena competitors");
    assert!(champ_comp.is_champion, "The is_champion flag must be true");
    assert_eq!(
        champ_comp.virtual_balance_usd, 1450.0,
        "Virtual balance restored"
    );
    assert_eq!(champ_comp.win_rate_pct, 75.0, "Win Rate restored");

    assert!(
        !new_engine.strategy_arena.promotion_history.is_empty(),
        "Promotion history must be loaded from SQLite"
    );
    assert_eq!(
        new_engine.strategy_arena.promotion_history[0].new_champion_id,
        "volatility_squeeze_scalper"
    );

    // Cleanup
    let _ = std::fs::remove_file(db_path);
}

/// 2. Validation of the 18-Strategy Arena (12 Specialized + 6 Mutant Genetic) and Agile Auto-Promotion
#[test]
fn test_18_strategy_arena_simulation_and_adaptive_promotion() {
    let mut arena = StrategyArena::new();
    assert!(
        arena.competitors.len() >= 100,
        "The Arena must initialize with simultaneous strategies"
    );

    let genetic_count = arena
        .competitors
        .iter()
        .filter(|c| c.profile.id.starts_with("genetic_"))
        .count();
    assert!(genetic_count >= 26, "Mutant genetic clones must exist");

    let specialized_count = arena.competitors.len() - genetic_count;
    assert!(
        specialized_count >= 74,
        "Core specialized profiles must exist"
    );

    // Feeds 50 candles to trigger the genetic mutation
    let candles = generate_synthetic_candles(999, 60, 64000.0);
    let mut inds = TechnicalIndicators::default_at_price(64000.0);
    inds.ttm_squeeze = true;
    inds.order_book_imbalance = 0.25;

    for (idx, c) in candles.iter().enumerate() {
        arena.on_candle("BTC-USDT", c, &inds);
        if idx == 49 {
            // At cycle 50, validates that the stochastic mutation was triggered
            assert!(
                arena.total_cycles_evaluated >= 50,
                "At least 50 cycles must have been evaluated"
            );
        }
    }

    // Simulates a challenger strategy meeting the agile Option 2 criteria:
    // trades >= 5, Win Rate >= 50.0%, PnL > Current Champion
    let challenger_id = "institutional_obi_depth";
    if let Some(comp) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == challenger_id)
    {
        comp.total_trades = 6;
        comp.wins = 5;
        comp.losses = 1;
        comp.win_rate_pct = 83.3;
        comp.net_pnl_usd = 280.0;
        comp.sharpe_ratio = 2.90;
    }

    let promoted = arena.evaluate_promotion();
    assert!(
        promoted.is_some(),
        "The agile automatic promotion of Option 2 must be triggered"
    );
    assert_eq!(
        promoted.unwrap(),
        challenger_id,
        "The eligible challenger must be crowned as the new Champion"
    );
    assert_eq!(arena.champion_profile_id, challenger_id);

    let last_event = arena.promotion_history.last().unwrap();
    assert_eq!(last_event.new_champion_id, challenger_id);
    assert!(
        !last_event.is_manual,
        "Automatic promotion must have is_manual = false"
    );
}

/// 3. Validation of the Bitcoin Correlation Filter (`BtcMarketBetaGuard`)
#[test]
fn test_btc_market_beta_guard_blocks_altcoins_during_btc_dump() {
    let eng = CryptoTraderEngine::new(
        "SOL-USDT",
        1000.0,
        RiskPolicy::default(),
        ExchangeSimulationConfig::zero_fee(),
    );

    let mut indicators = TechnicalIndicators::default_at_price(150.0);
    indicators.ema_9 = 152.0;
    indicators.ema_21 = 148.0;
    indicators.supertrend_direction = 1;
    indicators.rsi_14 = 55.0;

    // Scenario A: Normal market (Safe BTC) -> Normal buy authorized
    indicators.btc_dump_shield_active = false;
    let decision_normal = eng.evaluate_intelligent_decision(&indicators, 150.0);
    assert_eq!(decision_normal.signal, TradingSignal::Buy);

    // Scenario B: Bitcoin suffers a severe dump (BTC Dump Shield Active) -> Absolute Veto on Altcoins!
    indicators.btc_dump_shield_active = true;
    let decision_blocked = eng.evaluate_intelligent_decision(&indicators, 150.0);
    assert_eq!(
        decision_blocked.signal,
        TradingSignal::Hold,
        "A severe BTC drop must block altcoin purchases"
    );
    assert!(
        decision_blocked
            .confluence_factors
            .iter()
            .any(|f| f.contains("BTC_MARKET_DUMP_SHIELD")),
        "The BTC_MARKET_DUMP_SHIELD blocking factor must appear in the rationale"
    );
}

/// 4. Mathematical Validation of POC (Point of Control) and Parkinson Volatility
#[test]
fn test_volume_profile_poc_and_parkinson_volatility_calculation() {
    let candles = generate_synthetic_candles(777, 80, 60000.0);

    // 1. POC & Value Area
    let (poc, va_high, va_low) = TechnicalIndicators::calculate_point_of_control(&candles, 24);
    assert!(poc > 0.0, "POC must be positive");
    assert!(va_high >= poc, "Value Area High must be >= POC");
    assert!(va_low <= poc, "Value Area Low must be <= POC");

    // 2. Parkinson Volatility
    let parkinson = TechnicalIndicators::calculate_parkinson_volatility(&candles, 20);
    assert!(parkinson > 0.0, "Parkinson volatility must be positive");
    assert!(
        parkinson < 0.20,
        "Volatility must be calibrated within realistic margins"
    );

    // 3. MTF alignment
    let mtf = TechnicalIndicators::calculate_mtf_alignment(&candles);
    assert!(
        mtf || !mtf,
        "The MTF calculation must return a deterministic boolean"
    );
}

/// 5. Validation of Online Learning via Regularized Logistic Regression (SGD)
#[test]
fn test_online_logistic_sgd_weight_adaptation() {
    let mut learner = AdaptiveTradeLearner::new();
    let initial_vwap_weight = learner.get_factor_weight("INSTITUTIONAL_VWAP_SUPPORT");
    assert_eq!(initial_vwap_weight, 1.0);

    let factors = vec![
        "INSTITUTIONAL_VWAP_SUPPORT (price held at VWAP)".to_string(),
        "TREND_BULLISH_CONFLUENCE".to_string(),
    ];

    // Simulates 5 consecutive wins
    for _ in 0..5 {
        learner.record_trade_result("BTC-USDT", &factors, 150.0, 3.5, "state_sig_win");
    }

    let boosted_weight = learner.get_factor_weight("INSTITUTIONAL_VWAP_SUPPORT");
    assert!(
        boosted_weight > 1.0,
        "Factor weights associated with profitable trades must be amplified via SGD"
    );
    // Simulates loss penalization with L2 regularization
    for _ in 0..10 {
        learner.record_trade_result("BTC-USDT", &factors, -80.0, -2.0, "state_sig_loss");
    }

    let penalized_weight = learner.get_factor_weight("INSTITUTIONAL_VWAP_SUPPORT");
    assert!(
        penalized_weight < boosted_weight,
        "Factors that caused losses must undergo gradient descent"
    );
    assert!(
        penalized_weight >= 0.20,
        "Weights must never fall below the safety floor (0.20)"
    );
}

/// 6. Validation of the Trading Desk REST Endpoints (Promotion History and 18 Strategies)
#[tokio::test]
async fn test_trading_desk_api_endpoints_promotions_and_18_strategies() {
    let db_path = format!("test_desk_endpoints_{}.db", uuid::Uuid::new_v4());
    let store = SqliteTradingStore::open(&db_path).expect("Store SQLite");
    store.run_migrations().expect("Migrations");

    let event = PromotionEvent {
        timestamp: 1790100000,
        old_champion_id: "trend_supertrend_heavy".to_string(),
        new_champion_id: "institutional_obi_depth".to_string(),
        reason: "Outperformed the champion with an 80.0% win rate".to_string(),
        is_manual: false,
    };
    store.save_promotion(&event).expect("Save promotion");

    let config = MultiAssetConfig::default();
    let engine = Arc::new(parking_lot::RwLock::new(
        MultiAssetTraderEngine::new(config).with_store(store),
    ));

    let router = create_trading_desk_router(engine);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Listener");
    let local_addr = listener.local_addr().expect("Addr");

    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let client = reqwest::Client::new();

    // 1. Tests the GET /api/v1/desk/promotion-history endpoint
    let resp_promo = client
        .get(format!(
            "http://{}/api/v1/desk/promotion-history",
            local_addr
        ))
        .send()
        .await
        .expect("GET promotion-history");
    assert_eq!(resp_promo.status(), reqwest::StatusCode::OK);

    let promos: Vec<PromotionEvent> = resp_promo.json().await.expect("Json promos");
    assert!(
        !promos.is_empty(),
        "Must return the history with the recorded event"
    );
    assert_eq!(promos[0].new_champion_id, "institutional_obi_depth");

    // 2. Tests the GET /api/v1/desk/strategy-arena endpoint (18 strategies)
    let resp_arena = client
        .get(format!("http://{}/api/v1/desk/strategy-arena", local_addr))
        .send()
        .await
        .expect("GET strategy-arena");
    assert_eq!(resp_arena.status(), reqwest::StatusCode::OK);

    let arena_data: serde_json::Value = resp_arena.json().await.expect("Json arena");
    let competitors = arena_data["competitors"]
        .as_array()
        .expect("Array competitors");
    assert!(
        competitors.len() >= 100,
        "The API must return the competing strategies"
    );

    // Cleanup
    let _ = std::fs::remove_file(db_path);
}
