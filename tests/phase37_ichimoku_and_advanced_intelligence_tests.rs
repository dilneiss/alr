//! Phase 37 Integration Test Suite:
//! Ichimoku Kinko Hyo Indicator and Quadruple Kumo Cloud Confluence
//!
//! Strict validations of:
//! 1. Mathematical calculation of Tenkan-sen (9), Kijun-sen (26), Senkou Span A (average) and Senkou Span B (52).
//! 2. Rompimento de Alta da Nuvem (Kumo Breakout + TK Bullish Cross).
//! 3. Bearish Protective Barrier (Falling Knife Defense): Price below the Cloud summarily blocks buys.
//! 4. Early Exit on Kumo Breakdown: Price falling below the Cloud liquidates Long positions to stem losses.
//! 5. Exposure and integrity of the Ichimoku data in `DeskStatusSnapshot`.

use alr_connectors::trading::{
    generate_synthetic_candles, CryptoTraderEngine, ExchangeSimulationConfig, MultiAssetConfig,
    MultiAssetTraderEngine, OrderSide, RiskPolicy, TechnicalIndicators, TradingAction,
    TradingSignal,
};

#[test]
fn test_ichimoku_kinko_hyo_mathematical_calculation() {
    // Generates 60 trending candles
    let candles = generate_synthetic_candles(1234, 60, 60000.0);
    assert_eq!(candles.len(), 60);

    let (tenkan, kijun, span_a, span_b, is_above, is_below, tk_cross, cloud_bull) =
        TechnicalIndicators::calculate_ichimoku(&candles).expect("Ichimoku should compute");

    assert!(tenkan > 0.0, "Tenkan-sen must be positive");
    assert!(kijun > 0.0, "Kijun-sen must be positive");
    assert!(span_a > 0.0, "Senkou Span A must be positive");
    assert!(span_b > 0.0, "Senkou Span B must be positive");

    let expected_span_a = (tenkan + kijun) / 2.0;
    assert!(
        (span_a - expected_span_a).abs() < 1e-4,
        "Span A must be exactly the average between Tenkan and Kijun"
    );

    // is_above and is_below cannot both be true at the same time
    assert!(!(is_above && is_below));

    // Validates full integration in TechnicalIndicators
    let indicators = TechnicalIndicators::calculate(&candles).unwrap();
    assert_eq!(indicators.ichimoku_tenkan, tenkan);
    assert_eq!(indicators.ichimoku_kijun, kijun);
    assert_eq!(indicators.ichimoku_span_a, span_a);
    assert_eq!(indicators.ichimoku_span_b, span_b);
    assert_eq!(indicators.ichimoku_is_above_cloud, is_above);
    assert_eq!(indicators.ichimoku_is_below_cloud, is_below);
    assert_eq!(indicators.ichimoku_tk_cross_bullish, tk_cross);
    assert_eq!(indicators.ichimoku_cloud_bullish, cloud_bull);
}

#[test]
fn test_ichimoku_bullish_kumo_breakout_generates_high_conviction_buy() {
    let trader = CryptoTraderEngine::new(
        "BTC-USDT",
        20000.0,
        RiskPolicy::default(),
        ExchangeSimulationConfig::zero_fee(),
    );

    let mut indicators = TechnicalIndicators::default_at_price(65000.0);
    indicators.ema_9 = 65200.0;
    indicators.ema_21 = 64800.0;
    indicators.ema_50 = 64000.0;
    indicators.supertrend_direction = 1;
    indicators.adx_14 = 26.0;
    indicators.plus_di = 30.0;
    indicators.minus_di = 12.0;
    indicators.bollinger_bandwidth = 0.045;
    indicators.volume_ratio = 1.45;
    indicators.is_bullish_engulfing = true;

    // Configura Ichimoku com Kumo Breakout claro
    indicators.ichimoku_tenkan = 65100.0;
    indicators.ichimoku_kijun = 64600.0;
    indicators.ichimoku_span_a = 64500.0;
    indicators.ichimoku_span_b = 64100.0;
    indicators.ichimoku_is_above_cloud = true;
    indicators.ichimoku_is_below_cloud = false;
    indicators.ichimoku_tk_cross_bullish = true;
    indicators.ichimoku_cloud_bullish = true;

    let decision = trader.evaluate_intelligent_decision(&indicators, 65000.0);

    assert_eq!(
        decision.signal,
        TradingSignal::Buy,
        "Must emit Buy with strong Ichimoku confluence"
    );
    assert!(
        decision
            .confluence_factors
            .iter()
            .any(|f| f.contains("ICHIMOKU_BULLISH_BREAKOUT")),
        "Fatores devem conter o rompimento da Nuvem Ichimoku"
    );
    assert!(
        decision.probability_buy >= 0.85,
        "Buy probability must be >= 85%"
    );
    assert!(
        decision.position_size_multiplier >= 1.20,
        "The Kelly multiplier must be leveraged under high confluence"
    );
}

#[test]
fn test_ichimoku_bearish_cloud_barrier_blocks_buys_during_downtrend() {
    let trader = CryptoTraderEngine::new(
        "SOL-USDT",
        10000.0,
        RiskPolicy::default(),
        ExchangeSimulationConfig::zero_fee(),
    );

    let mut indicators = TechnicalIndicators::default_at_price(140.0);
    // Even if the fast averages crossed temporarily
    indicators.ema_9 = 141.0;
    indicators.ema_21 = 140.0;
    indicators.supertrend_direction = 1;

    // But the price is BELOW the Kumo Cloud (macro downtrend in Ichimoku)
    indicators.ichimoku_span_a = 148.0;
    indicators.ichimoku_span_b = 152.0;
    indicators.ichimoku_is_above_cloud = false;
    indicators.ichimoku_is_below_cloud = true; // Abaixo da Nuvem!
    indicators.ichimoku_tk_cross_bullish = false;

    let decision = trader.evaluate_intelligent_decision(&indicators, 140.0);

    assert_eq!(
        decision.signal,
        TradingSignal::Hold,
        "Price below the Ichimoku Cloud MUST block buys (Falling Knife Defense)"
    );
    assert!(
        decision
            .confluence_factors
            .iter()
            .any(|f| f.contains("ICHIMOKU_BEARISH_CLOUD_BARRIER")),
        "Fatores devem registrar a barreira de baixa da Nuvem de Ichimoku"
    );
}

#[test]
fn test_ichimoku_kumo_breakdown_early_exit_protects_capital() {
    let mut trader = CryptoTraderEngine::new(
        "ETH-USDT",
        10000.0,
        RiskPolicy::default(),
        ExchangeSimulationConfig::zero_fee(),
    );

    // Opens a Long position at $3,500
    let _ = trader
        .execute_order(
            TradingAction::Buy,
            OrderSide::Long,
            3500.0,
            "INITIAL_LONG_TEST",
        )
        .unwrap();

    let mut indicators = TechnicalIndicators::default_at_price(3460.0);
    // The Kumo Cloud was between $3,480 and $3,520, but price fell to $3,460 (above the $3,430 stop, but below the cloud)
    indicators.ichimoku_span_a = 3480.0;
    indicators.ichimoku_span_b = 3520.0;
    indicators.ichimoku_is_above_cloud = false;
    indicators.ichimoku_is_below_cloud = true; // Rompeu a base da Nuvem para baixo!

    let decision = trader.evaluate_intelligent_decision(&indicators, 3460.0);

    assert_eq!(
        decision.signal,
        TradingSignal::Sell,
        "An Ichimoku Cloud breakdown MUST trigger an emergency exit (Early Exit)"
    );
    assert_eq!(decision.market_regime, "IchimokuReversalExit");
    assert!(
        decision
            .confluence_factors
            .iter()
            .any(|f| f.contains("ICHIMOKU_KUMO_BREAKDOWN_EXIT")),
        "The exit factor must mention the Kumo Cloud breakdown"
    );
}

#[test]
fn test_ichimoku_data_presence_in_desk_snapshot() {
    let config = MultiAssetConfig::default();
    let mut desk = MultiAssetTraderEngine::new(config);

    // Feeds 60 candles for BTC
    let candles = generate_synthetic_candles(777, 60, 64000.0);
    for c in candles {
        let _ = desk.feed_candle("BTC-USDT", c);
    }

    let snapshot = desk.get_desk_snapshot();
    let btc = snapshot
        .assets
        .iter()
        .find(|a| a.asset == "BTC-USDT")
        .expect("BTC-USDT deve estar no snapshot");

    assert!(
        btc.ichimoku_cloud_top > 0.0,
        "The top of the Ichimoku Cloud must be computed"
    );
    assert!(
        btc.ichimoku_cloud_bottom > 0.0,
        "The base of the Ichimoku Cloud must be computed"
    );
    assert!(btc.ichimoku_cloud_top >= btc.ichimoku_cloud_bottom);
}
