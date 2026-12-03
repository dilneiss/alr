//! Phase 40 Integration Test Suite:
//! 100 Simultaneous Competing Profiles, Dynamic Ordering from Most to Least Promising,
//! and Champion Strategy Specialized per Cryptocurrency (Per-Asset Champions).

use alr_connectors::trading::{
    MultiAssetConfig, MultiAssetTraderEngine, SqliteTradingStore, StrategyArena, StrategyProfile,
    DEFAULT_MULTI_ASSET_BASKET,
};
use alr_connectors::trading_desk::{
    create_trading_desk_router, ApiResponse, PromoteAssetStrategyRequest,
};
use std::sync::Arc;
/// 1. Validation of the Exact Initialization of 100 Simultaneous Competing Profiles
#[test]
fn test_100_concurrent_profiles_initialization_and_families() {
    let profiles = StrategyProfile::default_profiles();
    assert!(
        profiles.len() >= 100 && profiles.len() == 200,
        "The default list must contain 200 competing profiles (100 crypto + 100 forex)"
    );

    // Validates that all IDs are strictly unique
    let mut ids = std::collections::HashSet::new();
    for p in &profiles {
        assert!(
            ids.insert(p.id.clone()),
            "Duplicate strategy ID detected: {}",
            p.id
        );
        assert!(!p.name.is_empty(), "Strategy name cannot be empty");
        assert!(p.min_confluence >= 1, "Minimum confluence must be >= 1");
        assert!(p.min_probability > 0.5, "Minimum probability must be > 0.5");
        assert!(p.stop_loss_atr_mult > 0.0, "ATR Stop must be > 0.0");
        assert!(
            p.take_profit_atr_mult > p.stop_loss_atr_mult,
            "Take Profit must be greater than Stop"
        );
    }

    // Validates the presence of the 20 genetic profiles
    let genetic_count = profiles
        .iter()
        .filter(|p| p.id.starts_with("genetic_"))
        .count();
    assert!(
        genetic_count >= 26,
        "Total mutant genetic crypto clones must be >= 26"
    );

    // Validates the presence of the backward-compatible original champions
    assert!(profiles.iter().any(|p| p.id == "trend_supertrend_heavy"));
    assert!(profiles
        .iter()
        .any(|p| p.id == "volatility_squeeze_scalper"));
    assert!(profiles
        .iter()
        .any(|p| p.id == "institutional_volume_profile"));
}

/// 2. Validation of Dynamic Ordering from Most to Least Promising (Ranking 1 to 100)
#[test]
fn test_dynamic_ranking_from_most_promising_to_least() {
    let mut arena = StrategyArena::new();
    assert!(arena.competitors.len() >= 100 && arena.competitors.len() == 200);
    // Configura 3 competidores com desempenhos artificiais distintos
    // Competidor A: Excelente Sharpe (2.8) e Win Rate 75%
    if let Some(c) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == "trend_supertrend_heavy")
    {
        c.total_trades = 10;
        c.wins = 8;
        c.losses = 2;
        c.win_rate_pct = 80.0;
        c.net_pnl_usd = 350.0;
        c.sharpe_ratio = 2.80;
        c.max_drawdown_pct = 2.0;
    }

    // Competidor B: Desempenho Mediano
    if let Some(c) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == "mean_reversion_rsi_donchian")
    {
        c.total_trades = 10;
        c.wins = 5;
        c.losses = 5;
        c.win_rate_pct = 50.0;
        c.net_pnl_usd = 50.0;
        c.sharpe_ratio = 1.10;
        c.max_drawdown_pct = 5.0;
    }

    // Competitor C: Loss
    if let Some(c) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == "volatility_squeeze_scalper")
    {
        c.total_trades = 10;
        c.wins = 2;
        c.losses = 8;
        c.win_rate_pct = 20.0;
        c.net_pnl_usd = -180.0;
        c.sharpe_ratio = -0.90;
        c.max_drawdown_pct = 18.0;
    }

    // Triggers reordering by promise
    arena.sort_by_promise();

    // Validates that Competitor A is at the top (#1) with the highest score
    assert_eq!(arena.competitors[0].profile.id, "trend_supertrend_heavy");
    assert_eq!(
        arena.competitors[0].rank, 1,
        "The first place must have rank 1"
    );
    assert!(
        arena.competitors[0].promising_score > arena.competitors[1].promising_score,
        "The #1 score must be higher than #2"
    );

    // Validates strict monotonically decreasing ordering
    for i in 0..arena.competitors.len() - 1 {
        assert!(
            arena.competitors[i].promising_score >= arena.competitors[i + 1].promising_score,
            "The list must be strictly ordered from most to least promising (i={} vs i+1={})",
            i,
            i + 1
        );
        assert_eq!(
            arena.competitors[i].rank,
            i + 1,
            "Sequential numeric rank 1..100"
        );
    }
}

/// 3. Validation of Champion Strategies Specialized per Cryptocurrency (Per-Asset Champions)
#[test]
fn test_per_asset_champion_tracking_and_specialization() {
    let mut arena = StrategyArena::new();

    // Validates that all 7 basket coins have a registered initial champion
    for &asset in &DEFAULT_MULTI_ASSET_BASKET {
        assert!(
            arena.asset_champions.contains_key(asset),
            "Coin {} must have an active champion in the arena",
            asset
        );
    }

    // Simulates that for DOGE-USDT the best strategy was Volatility Squeeze
    if let Some(c) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == "volatility_squeeze_scalper")
    {
        *c.asset_trades.entry("DOGE-USDT".to_string()).or_insert(0) = 8;
        *c.asset_wins.entry("DOGE-USDT".to_string()).or_insert(0) = 7;
        *c.asset_pnl.entry("DOGE-USDT".to_string()).or_insert(0.0) = 195.0;
    }

    // Simulates that for BTC-USDT the best strategy was Institutional VWAP
    if let Some(c) = arena
        .competitors
        .iter_mut()
        .find(|c| c.profile.id == "institutional_vwap_mfi")
    {
        *c.asset_trades.entry("BTC-USDT".to_string()).or_insert(0) = 6;
        *c.asset_wins.entry("BTC-USDT".to_string()).or_insert(0) = 5;
        *c.asset_pnl.entry("BTC-USDT".to_string()).or_insert(0.0) = 420.0;
    }

    // Evaluates per-asset promotion for DOGE
    let doge_promoted = arena.evaluate_asset_promotion("DOGE-USDT");
    assert!(
        doge_promoted.is_some(),
        "DOGE must elect its own specific champion"
    );
    assert_eq!(doge_promoted.unwrap(), "volatility_squeeze_scalper");
    assert_eq!(
        arena.asset_champions.get("DOGE-USDT").unwrap(),
        "volatility_squeeze_scalper"
    );

    // Evaluates per-asset promotion for BTC
    let btc_promoted = arena.evaluate_asset_promotion("BTC-USDT");
    assert!(
        btc_promoted.is_some(),
        "BTC must elect its own specific champion"
    );
    assert_eq!(btc_promoted.unwrap(), "institutional_vwap_mfi");
    assert_eq!(
        arena.asset_champions.get("BTC-USDT").unwrap(),
        "institutional_vwap_mfi"
    );

    // Proves that EACH cryptocurrency has a different specialized strategy!
    assert_ne!(
        arena.asset_champions.get("BTC-USDT").unwrap(),
        arena.asset_champions.get("DOGE-USDT").unwrap(),
        "BTC and DOGE must operate with distinct strategies adapted to their volatility"
    );
}

/// 4. Validation of Per-Asset Champion Persistence in SQLite (`trading_asset_champions`)
#[test]
fn test_per_asset_promotion_persistence_in_sqlite() {
    let db_path = format!("test_asset_champs_{}.db", uuid::Uuid::new_v4());
    let store = SqliteTradingStore::open(&db_path).expect("Store SQLite");
    store.run_migrations().expect("Migrações");

    // Saves specialized champions for 3 coins
    store
        .save_asset_champion("BTC-USDT", "institutional_vwap_mfi")
        .expect("Salvar BTC");
    store
        .save_asset_champion("DOGE-USDT", "volatility_squeeze_scalper")
        .expect("Salvar DOGE");
    store
        .save_asset_champion("SOL-USDT", "trend_breakout_accelerator")
        .expect("Salvar SOL");

    // Recarrega do banco
    let loaded = store
        .load_asset_champions()
        .expect("Carregar campeãs por ativo");
    assert_eq!(loaded.get("BTC-USDT").unwrap(), "institutional_vwap_mfi");
    assert_eq!(
        loaded.get("DOGE-USDT").unwrap(),
        "volatility_squeeze_scalper"
    );
    assert_eq!(
        loaded.get("SOL-USDT").unwrap(),
        "trend_breakout_accelerator"
    );

    // Full engine restart
    let config = MultiAssetConfig::default();
    let mut engine = MultiAssetTraderEngine::new(config).with_store(store);
    engine
        .restore_open_positions_from_store()
        .expect("Restaurar estado");

    // Validates that each coin's execution engine inherited the weights of its respective champion
    assert_eq!(
        engine
            .strategy_arena
            .asset_champions
            .get("BTC-USDT")
            .unwrap(),
        "institutional_vwap_mfi"
    );
    assert_eq!(
        engine
            .strategy_arena
            .asset_champions
            .get("DOGE-USDT")
            .unwrap(),
        "volatility_squeeze_scalper"
    );

    let btc_engine = engine.engines.get("BTC-USDT").unwrap();
    assert_eq!(
        btc_engine
            .learner
            .get_factor_weight("INSTITUTIONAL_VWAP_SUPPORT"),
        2.9,
        "The BTC engine must use its champion's weight (VWAP 2.9x)"
    );

    let doge_engine = engine.engines.get("DOGE-USDT").unwrap();
    assert_eq!(
        doge_engine
            .learner
            .get_factor_weight("TTM_VOLATILITY_SQUEEZE"),
        3.0,
        "The DOGE engine must use its champion's weight (Squeeze 3.0x)"
    );

    let _ = std::fs::remove_file(db_path);
}

/// 5. Validation of the REST API Endpoints for Asset-Specific Promotion
#[tokio::test]
async fn test_api_endpoints_per_asset_arena_and_asset_promotion() {
    let db_path = format!("test_api_asset_promo_{}.db", uuid::Uuid::new_v4());
    let store = SqliteTradingStore::open(&db_path).expect("Store SQLite");
    store.run_migrations().expect("Migrações");

    let config = MultiAssetConfig::default();
    let engine = Arc::new(parking_lot::RwLock::new(
        MultiAssetTraderEngine::new(config).with_store(store),
    ));

    let router = create_trading_desk_router(engine.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("Listener");
    let local_addr = listener.local_addr().expect("Addr");

    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let client = reqwest::Client::new();

    // 1. Promotes a specific strategy for SOL-USDT via POST /api/v1/desk/promote-asset-strategy
    let req = PromoteAssetStrategyRequest {
        asset: "SOL-USDT".to_string(),
        profile_id: "trend_breakout_accelerator".to_string(),
    };

    let resp = client
        .post(format!(
            "http://{}/api/v1/desk/promote-asset-strategy",
            local_addr
        ))
        .json(&req)
        .send()
        .await
        .expect("POST promote-asset-strategy");

    assert_eq!(resp.status(), reqwest::StatusCode::OK);
    let api_res: ApiResponse = resp.json().await.expect("Json ApiResponse");
    assert!(api_res.success);
    assert!(api_res.message.contains("SOL-USDT"));

    // 2. Queries the desk status and confirms that SOL-USDT now has its specific champion
    let resp_status = client
        .get(format!("http://{}/api/v1/desk/status", local_addr))
        .send()
        .await
        .expect("GET status");
    assert_eq!(resp_status.status(), reqwest::StatusCode::OK);

    let status_json: serde_json::Value = resp_status.json().await.expect("Json status");
    let sol_status = status_json["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["asset"] == "SOL-USDT")
        .expect("Ativo SOL-USDT deve constar na lista");

    assert_eq!(
        sol_status["champion_profile_id"].as_str().unwrap(),
        "trend_breakout_accelerator",
        "The SOL-USDT asset must report its exclusive champion via the API"
    );

    let _ = std::fs::remove_file(db_path);
}
