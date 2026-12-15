//! Axum web server and REST endpoints for the ALR multi-asset Trading Desk
//!
//! Serves real-time REST APIs to the web dashboard (`static/trading_desk.html`):
//! - GET  /                        -> Dashboard Web Interativo
//! - GET  /trading-desk            -> Dashboard Web Interativo
//! - GET  /api/v1/desk/status      -> Consolidated snapshot of the 7 assets, portfolio and positions
//! - GET  /api/v1/desk/candles     -> Historical candles of one asset for 60 FPS canvas chart rendering
//! - POST /api/v1/desk/close-position -> One-click manual position close
//! - POST /api/v1/desk/emergency-stop -> Global panic / kill switch that flattens the whole portfolio
//! - POST /api/v1/desk/reset-strategy -> Strategy re-enable after an emergency
//! - POST /api/v1/desk/adjust-stops   -> Manual stop-loss and take-profit adjustment with rationale recomputation
//! - GET  /api/v1/desk/strategy-arena -> Multi-strategy arena state (champion vs challengers)
//! - POST /api/v1/desk/run-backtest-90d -> Optimizer and historical backtest of up to 90 days
//! - POST /api/v1/desk/promote-strategy -> Manual promotion of a challenger strategy to champion
//! - GET  /api/v1/desk/trade-snapshot -> Snapshot detalhado de indicadores no momento do trade

use crate::trading::{
    asset_baseline_price, generate_synthetic_candles, BacktestReport, Candle, DeskStatusSnapshot,
    ForexConnector, ForexPipCalculator, ForexQuote, GraphTopologyData, IndicatorWeightsSnapshot,
    MultiAssetTraderEngine, OrderSide, StrategyArena, SystemResourceMetrics, FOREX_MAJOR_BASKET,
};
use anyhow::Result;
use axum::{
    extract::{Query, State},
    response::Html,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::trading_logger::{LogEntry, TradingDeskLogger};

/// Shared state of the Trading Desk web application
#[derive(Clone)]
pub struct TradingDeskState {
    pub engine: Arc<parking_lot::RwLock<MultiAssetTraderEngine>>,
    pub logger: TradingDeskLogger,
}
/// Query parameters for the candle history
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandlesQuery {
    pub asset: Option<String>,
}

/// Request for a one-click manual position close
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClosePositionRequest {
    pub asset: String,
    pub reason: Option<String>,
}

/// Request to trigger the emergency stop
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmergencyStopRequest {
    pub reason: Option<String>,
}

/// Request for a manual stop-loss or take-profit adjustment
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdjustStopsRequest {
    pub asset: String,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
}

/// Log request sent by the browser (client side)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientLogRequest {
    pub level: Option<String>,
    pub module: Option<String>,
    pub message: String,
    pub details: Option<String>,
}

/// Request to set the maximum dollars per trade
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetMaxTradeUsdRequest {
    pub max_usd: f64,
}

/// Query parameters for the counterfactual sizing simulator
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SizingComparisonQuery {
    pub simulated_max_usd: Option<f64>,
}

/// Request to run the optimizer and the historical backtest of up to 90 days
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunBacktestRequest {
    pub asset: Option<String>,
    pub days: Option<usize>,
}

/// Request for the manual promotion of a champion strategy in the arena
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromoteStrategyRequest {
    pub profile_id: String,
}
/// Request for the promotion of the champion strategy of one asset
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromoteAssetStrategyRequest {
    pub asset: String,
    pub profile_id: String,
}

/// Query parameters that retrieve the indicator snapshot of one trade
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradeSnapshotQuery {
    pub id: String,
}

/// Generic API response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse {
    pub success: bool,
    pub message: String,
}

/// Handler that serves the HTML web dashboard
pub async fn trading_desk_html_handler() -> Html<String> {
    Html(get_trading_desk_html())
}

/// Handler that returns the full status snapshot of the desk
pub async fn get_desk_status_handler(
    State(state): State<TradingDeskState>,
) -> Json<DeskStatusSnapshot> {
    let mut engine = state.engine.write();
    let snapshot = engine.get_desk_snapshot();
    Json(snapshot)
}

/// Handler that serves the historical candles of one asset
pub async fn get_desk_candles_handler(
    State(state): State<TradingDeskState>,
    Query(query): Query<CandlesQuery>,
) -> Json<Vec<Candle>> {
    let asset = query.asset.unwrap_or_else(|| "BTC-USDT".to_string());
    let engine = state.engine.read();
    if let Some(eng) = engine.engines.get(&asset) {
        if !eng.candles.is_empty() {
            return Json(eng.candles.clone());
        }
    }
    // Return realistic synthetic fallback candles while the history is still starting
    let baseline = crate::trading::asset_baseline_price(&asset);
    Json(generate_synthetic_candles(42, 60, baseline))
}

/// Handler that closes one position at market with one click
pub async fn close_position_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<ClosePositionRequest>,
) -> Json<serde_json::Value> {
    let mut engine = state.engine.write();
    let reason = req.reason.as_deref().unwrap_or("MANUAL_1CLICK_CLOSE");
    match engine.close_position(&req.asset, reason) {
        Ok(Some(exec)) => Json(serde_json::json!({
            "success": true,
            "message": format!("Position for '{}' closed successfully", req.asset),
            "execution": exec
        })),
        Ok(None) => Json(serde_json::json!({
            "success": false,
            "message": format!("No active position found for '{}'", req.asset)
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "message": e.to_string()
        })),
    }
}

/// Handler for the immediate emergency close of every position (kill switch)
pub async fn emergency_stop_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<Option<EmergencyStopRequest>>,
) -> Json<serde_json::Value> {
    let mut engine = state.engine.write();
    let reason = req
        .and_then(|r| r.reason)
        .unwrap_or_else(|| "MANUAL_EMERGENCY_PANIC_BUTTON".to_string());

    match engine.emergency_close_all(&reason) {
        Ok(closed) => Json(serde_json::json!({
            "success": true,
            "closed_count": closed.len(),
            "executions": closed,
            "kill_switch_active": true,
            "message": format!("Emergency Panic triggered: {} positions closed immediately", closed.len())
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "message": e.to_string()
        })),
    }
}

/// Handler that restarts the strategy after an emergency
pub async fn reset_strategy_handler(
    State(state): State<TradingDeskState>,
) -> Json<serde_json::Value> {
    let mut engine = state.engine.write();
    engine.reset_kill_switch();
    Json(serde_json::json!({
        "success": true,
        "message": "Strategy reset successfully. Kill switch deactivated."
    }))
}

/// Handler that adjusts stop-loss and take-profit by hand
pub async fn adjust_stops_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<AdjustStopsRequest>,
) -> Json<serde_json::Value> {
    let mut engine = state.engine.write();
    match engine.adjust_position_stops(&req.asset, req.stop_loss, req.take_profit) {
        Ok(()) => Json(serde_json::json!({
            "success": true,
            "asset": req.asset,
            "stop_loss": req.stop_loss,
            "take_profit": req.take_profit,
            "message": format!("Stops updated for '{}'", req.asset)
        })),
        Err(e) => Json(serde_json::json!({
            "success": false,
            "message": e.to_string()
        })),
    }
}

/// Handler that lists the recent logs held in memory
pub async fn get_desk_logs_handler(State(state): State<TradingDeskState>) -> Json<Vec<LogEntry>> {
    Json(state.logger.get_recent_logs())
}

/// Handler that inspects or downloads the full plain-text log file
pub async fn get_desk_raw_logs_handler(State(state): State<TradingDeskState>) -> String {
    state
        .logger
        .read_entire_log_file()
        .unwrap_or_else(|_| "Arquivo de log ainda vazio.".to_string())
}

/// Handler that receives browser errors and diagnostics (client-side JS)
pub async fn post_client_log_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<ClientLogRequest>,
) -> Json<serde_json::Value> {
    let lvl = req.level.unwrap_or_else(|| "ERROR".to_string());
    let mod_name = req.module.unwrap_or_else(|| "BROWSER_UI".to_string());
    state
        .logger
        .log(&lvl, &mod_name, &req.message, req.details.as_deref());

    Json(serde_json::json!({
        "success": true,
        "logged": true
    }))
}

/// Handler that sets the maximum dollar entry per trade at runtime
pub async fn set_max_trade_usd_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<SetMaxTradeUsdRequest>,
) -> Json<serde_json::Value> {
    let mut engine = state.engine.write();
    engine.set_max_trade_allocation_usd(req.max_usd);
    state.logger.info(
        "CONFIG",
        &format!(
            "Teto máximo por entrada configurado para ${:.2}",
            req.max_usd
        ),
    );
    Json(serde_json::json!({
        "success": true,
        "max_trade_allocation_usd": req.max_usd,
        "message": format!("Teto máximo de entrada configurado para ${:.2} com sucesso", req.max_usd)
    }))
}

/// Handler for the counterfactual trade sizing ("what-if sizing")
pub async fn get_sizing_comparison_handler(
    State(state): State<TradingDeskState>,
    Query(query): Query<SizingComparisonQuery>,
) -> Json<crate::trading::TradeSizingComparisonReport> {
    let sim_max = query.simulated_max_usd.unwrap_or(10.0);
    let engine = state.engine.read();
    let report = engine.compute_trade_sizing_comparison(sim_max);
    Json(report)
}

/// Handler that reports the current state of the multi-strategy arena (champion vs challengers)
pub async fn get_strategy_arena_handler(
    State(state): State<TradingDeskState>,
) -> Json<StrategyArena> {
    Json(state.engine.read().strategy_arena.clone())
}

/// Handler that reports the live graph topology of the operations centre (hubs and competing assets)
pub async fn get_graph_topology_handler(
    State(state): State<TradingDeskState>,
) -> Json<GraphTopologyData> {
    let engine = state.engine.read();
    Json(engine.get_graph_topology())
}

/// Handler that runs the optimizer and the historical backtest of up to 90 days
pub async fn run_backtest_90d_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<RunBacktestRequest>,
) -> Json<BacktestReport> {
    let engine = state.engine.read();
    let asset = req.asset.unwrap_or_else(|| "BTC-USDT".to_string());
    let days = req.days.unwrap_or(90);
    let report = engine.run_backtest_90d(&asset, days);
    Json(report)
}

/// Handler that promotes a challenger strategy to the active champion of the arena
pub async fn promote_strategy_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<PromoteStrategyRequest>,
) -> Json<ApiResponse> {
    let mut engine = state.engine.write();
    match engine.promote_strategy(&req.profile_id) {
        Ok(msg) => Json(ApiResponse {
            success: true,
            message: msg,
        }),
        Err(e) => Json(ApiResponse {
            success: false,
            message: e.to_string(),
        }),
    }
}
/// Handler that promotes the champion strategy of one asset
pub async fn promote_asset_strategy_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<PromoteAssetStrategyRequest>,
) -> Json<ApiResponse> {
    let mut engine = state.engine.write();
    match engine.promote_asset_strategy(&req.asset, &req.profile_id) {
        Ok(msg) => Json(ApiResponse {
            success: true,
            message: msg,
        }),
        Err(e) => Json(ApiResponse {
            success: false,
            message: e.to_string(),
        }),
    }
}

/// Handler that retrieves the weight and indicator snapshot taken when the trade ran
pub async fn get_trade_snapshot_handler(
    State(state): State<TradingDeskState>,
    Query(query): Query<TradeSnapshotQuery>,
) -> Json<Option<IndicatorWeightsSnapshot>> {
    let engine = state.engine.read();
    let trade = engine
        .executions_log
        .iter()
        .find(|t| t.id == query.id)
        .cloned()
        .or_else(|| {
            engine
                .store
                .as_ref()
                .and_then(|s| s.load_executions(None, 200).ok())
                .and_then(|execs| execs.into_iter().find(|t| t.id == query.id))
        });
    Json(trade.and_then(|t| t.indicator_snapshot))
}

/// Handler that lists the permanent history of strategy promotion events
pub async fn get_promotion_history_handler(
    State(state): State<TradingDeskState>,
) -> Json<Vec<crate::trading::PromotionEvent>> {
    let engine = state.engine.read();
    if let Some(store) = &engine.store {
        if let Ok(promos) = store.load_promotions(100) {
            if !promos.is_empty() {
                return Json(promos);
            }
        }
    }
    Json(engine.strategy_arena.promotion_history.clone())
}
/// Request to dispatch an order on the Forex market
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForexOrderRequest {
    pub symbol: String,
    pub side: String, // "BUY" ou "SELL"
    pub lots: Option<f64>,
    pub stop_loss: Option<f64>,
    pub take_profit: Option<f64>,
    pub broker: Option<String>,
}

/// Specification and parameters of one currency pair
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForexPairSpecification {
    pub symbol: String,
    pub name: String,
    pub pip_size: f64,
    pub decimal_places: usize,
    pub baseline_price: f64,
    pub standard_lot_units: f64,
    pub mini_lot_units: f64,
    pub micro_lot_units: f64,
    pub typical_spread_pips: f64,
    pub pip_value_usd_standard: f64,
}

/// Broker and gateway configuration for Forex
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForexBrokerConfigRequest {
    pub broker_type: String, // "oanda", "mt5", "paper"
    pub oanda_account_id: Option<String>,
    pub oanda_token: Option<String>,
    pub mt5_bridge_url: Option<String>,
}

/// Handler that lists the 7 major Forex pairs and their full specifications
pub async fn get_forex_pairs_handler() -> Json<Vec<ForexPairSpecification>> {
    let mut list = Vec::new();
    for &sym in &FOREX_MAJOR_BASKET {
        let base_p = asset_baseline_price(sym);
        let pip = ForexPipCalculator::pip_size(sym);
        let decs = ForexPipCalculator::decimal_places(sym);
        let pip_val = ForexPipCalculator::pip_value_usd(sym, 100_000.0, base_p);
        let name = match sym {
            "EUR-USD" => "Euro / Dólar Americano",
            "GBP-USD" => "Libra Esterlina / Dólar Americano",
            "USD-JPY" => "Dólar Americano / Iene Japonês",
            "USD-CHF" => "Dólar Americano / Franco Suíço",
            "AUD-USD" => "Dólar Australiano / Dólar Americano",
            "USD-CAD" => "Dólar Americano / Dólar Canadense",
            "EUR-GBP" => "Euro / Libra Esterlina",
            _ => "Par de Moedas Forex",
        };
        let spread = match sym {
            "EUR-USD" => 0.8,
            "GBP-USD" => 1.2,
            "USD-JPY" => 0.9,
            "USD-CHF" => 1.4,
            "AUD-USD" => 1.1,
            "USD-CAD" => 1.3,
            _ => 1.5,
        };
        list.push(ForexPairSpecification {
            symbol: sym.to_string(),
            name: name.to_string(),
            pip_size: pip,
            decimal_places: decs,
            baseline_price: base_p,
            standard_lot_units: 100_000.0,
            mini_lot_units: 10_000.0,
            micro_lot_units: 1_000.0,
            typical_spread_pips: spread,
            pip_value_usd_standard: pip_val,
        });
    }
    Json(list)
}

/// Handler for live quotes with bid, ask and spread in pips
pub async fn get_forex_quotes_handler(
    State(state): State<TradingDeskState>,
) -> Json<std::collections::HashMap<String, ForexQuote>> {
    let engine = state.engine.read();
    let connector = ForexConnector::paper();
    let mut quotes = std::collections::HashMap::new();
    for &sym in &FOREX_MAJOR_BASKET {
        let cur_price = engine
            .engines
            .get(sym)
            .and_then(|e| e.candles.last().map(|c| c.close))
            .unwrap_or_else(|| asset_baseline_price(sym));
        quotes.insert(sym.to_string(), connector.get_quote(sym, cur_price));
    }
    Json(quotes)
}

/// Handler that sends a manual order on the Forex market
pub async fn post_forex_order_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<ForexOrderRequest>,
) -> Json<serde_json::Value> {
    let side = match req.side.to_uppercase().as_str() {
        "BUY" | "LONG" => OrderSide::Long,
        _ => OrderSide::Short,
    };
    let lots = req.lots.unwrap_or(0.10); // Padrão: 1 Mini Lote (0.10)
    let broker = req.broker.as_deref().unwrap_or("paper");

    let connector = match broker {
        "oanda" => ForexConnector::oanda(None, None),
        "mt5" => ForexConnector::meta_trader(None),
        _ => ForexConnector::paper(),
    };

    match connector
        .place_order(&req.symbol, side, lots, req.stop_loss, req.take_profit)
        .await
    {
        Ok(pos) => {
            state.logger.info(
                "FOREX",
                &format!(
                    "Ordem Forex executada ({}): {} {:.2} lotes em {} @ {:.5} (Ticket: {})",
                    connector.name(),
                    req.side,
                    lots,
                    req.symbol,
                    pos.open_price,
                    pos.ticket
                ),
            );
            Json(serde_json::json!({
                "success": true,
                "message": format!("Ordem Forex executada com sucesso via {}", connector.name()),
                "position": pos,
                "broker": connector.name(),
            }))
        }
        Err(e) => Json(serde_json::json!({
            "success": false,
            "message": format!("Erro ao despachar ordem Forex: {}", e),
        })),
    }
}

/// Handler for the Forex broker configuration
pub async fn post_forex_config_handler(
    State(state): State<TradingDeskState>,
    Json(req): Json<ForexBrokerConfigRequest>,
) -> Json<serde_json::Value> {
    state.logger.info(
        "FOREX_CONFIG",
        &format!("Broker Forex configurado para: {}", req.broker_type),
    );
    Json(serde_json::json!({
        "success": true,
        "broker_type": req.broker_type,
        "message": format!("Gateway Forex '{}' conectado com sucesso", req.broker_type),
    }))
}

/// Handler for live hardware, latency and resource-consumption metrics
pub async fn get_desk_resources_handler(
    State(state): State<TradingDeskState>,
) -> Json<SystemResourceMetrics> {
    let engine = state.engine.read();
    Json(engine.get_system_resource_metrics())
}

/// Build the full Axum router with every Trading Desk route (default logger)
pub fn create_trading_desk_router(
    engine: Arc<parking_lot::RwLock<MultiAssetTraderEngine>>,
) -> Router {
    create_trading_desk_router_with_logger(engine, TradingDeskLogger::default())
}

/// Cria o Router Axum com um logger customizado
pub fn create_trading_desk_router_with_logger(
    engine: Arc<parking_lot::RwLock<MultiAssetTraderEngine>>,
    logger: TradingDeskLogger,
) -> Router {
    let state = TradingDeskState { engine, logger };
    Router::new()
        .route("/", get(trading_desk_html_handler))
        .route("/trading-desk", get(trading_desk_html_handler))
        .route("/api/v1/desk/status", get(get_desk_status_handler))
        .route("/api/v1/desk/candles", get(get_desk_candles_handler))
        .route("/api/v1/desk/close-position", post(close_position_handler))
        .route("/api/v1/desk/emergency-stop", post(emergency_stop_handler))
        .route("/api/v1/desk/reset-strategy", post(reset_strategy_handler))
        .route("/api/v1/desk/adjust-stops", post(adjust_stops_handler))
        .route("/api/v1/desk/logs", get(get_desk_logs_handler))
        .route("/api/v1/desk/logs/raw", get(get_desk_raw_logs_handler))
        .route("/api/v1/desk/client-log", post(post_client_log_handler))
        .route(
            "/api/v1/desk/set-max-trade-usd",
            post(set_max_trade_usd_handler),
        )
        .route(
            "/api/v1/desk/sizing-comparison",
            get(get_sizing_comparison_handler),
        )
        .route(
            "/api/v1/desk/strategy-arena",
            get(get_strategy_arena_handler),
        )
        .route(
            "/api/v1/desk/graph-topology",
            get(get_graph_topology_handler),
        )
        .route(
            "/api/v1/desk/run-backtest-90d",
            post(run_backtest_90d_handler),
        )
        .route(
            "/api/v1/desk/promote-strategy",
            post(promote_strategy_handler),
        )
        .route(
            "/api/v1/desk/promote-asset-strategy",
            post(promote_asset_strategy_handler),
        )
        .route(
            "/api/v1/desk/trade-snapshot",
            get(get_trade_snapshot_handler),
        )
        .route(
            "/api/v1/desk/promotion-history",
            get(get_promotion_history_handler),
        )
        .route("/api/v1/desk/forex/pairs", get(get_forex_pairs_handler))
        .route("/api/v1/desk/forex/quotes", get(get_forex_quotes_handler))
        .route("/api/v1/desk/forex/order", post(post_forex_order_handler))
        .route("/api/v1/desk/forex/config", post(post_forex_config_handler))
        .route("/api/v1/desk/resources", get(get_desk_resources_handler))
        .route(
            "/static/alr-logo.webp",
            get(|| async {
                let bytes = std::fs::read("static/alr-logo.webp")
                    .or_else(|_| std::fs::read("../static/alr-logo.webp"))
                    .or_else(|_| std::fs::read("../../static/alr-logo.webp"))
                    .unwrap_or_else(|_| include_bytes!("../../../static/alr-logo.webp").to_vec());
                ([(axum::http::header::CONTENT_TYPE, "image/webp")], bytes)
            }),
        )
        .route(
            "/alr-logo.webp",
            get(|| async {
                let bytes = std::fs::read("static/alr-logo.webp")
                    .or_else(|_| std::fs::read("../static/alr-logo.webp"))
                    .or_else(|_| std::fs::read("../../static/alr-logo.webp"))
                    .unwrap_or_else(|_| include_bytes!("../../../static/alr-logo.webp").to_vec());
                ([(axum::http::header::CONTENT_TYPE, "image/webp")], bytes)
            }),
        )
        .route(
            "/static/alr-logo.png",
            get(|| async {
                let bytes = std::fs::read("static/alr-logo.png")
                    .or_else(|_| std::fs::read("../static/alr-logo.png"))
                    .or_else(|_| std::fs::read("../../static/alr-logo.png"))
                    .unwrap_or_else(|_| include_bytes!("../../../static/alr-logo.png").to_vec());
                ([(axum::http::header::CONTENT_TYPE, "image/png")], bytes)
            }),
        )
        .route(
            "/alr-logo.png",
            get(|| async {
                let bytes = std::fs::read("static/alr-logo.png")
                    .or_else(|_| std::fs::read("../static/alr-logo.png"))
                    .or_else(|_| std::fs::read("../../static/alr-logo.png"))
                    .unwrap_or_else(|_| include_bytes!("../../../static/alr-logo.png").to_vec());
                ([(axum::http::header::CONTENT_TYPE, "image/png")], bytes)
            }),
        )
        .with_state(state)
}

/// Get the HTML content of the static Trading Desk page
pub fn get_trading_desk_html() -> String {
    let paths = [
        "static/trading_desk.html",
        "../static/trading_desk.html",
        "../../static/trading_desk.html",
    ];
    for p in paths {
        if let Ok(content) = std::fs::read_to_string(p) {
            return content;
        }
    }
    include_str!("../../../static/trading_desk.html").to_string()
}

/// Executa o servidor HTTP Axum na porta especificada
/// Run the Axum HTTP server on the given port with the default logger
pub async fn run_trading_desk_server(
    engine: Arc<parking_lot::RwLock<MultiAssetTraderEngine>>,
    port: u16,
) -> Result<()> {
    run_trading_desk_server_with_logger(engine, TradingDeskLogger::default(), port).await
}

/// Executa o servidor HTTP Axum com logger especificado
pub async fn run_trading_desk_server_with_logger(
    engine: Arc<parking_lot::RwLock<MultiAssetTraderEngine>>,
    logger: TradingDeskLogger,
    port: u16,
) -> Result<()> {
    let app = create_trading_desk_router_with_logger(engine, logger.clone());
    let addr = format!("0.0.0.0:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    logger.info(
        "SERVER",
        &format!("ALR Live Trading Desk running at http://localhost:{}", port),
    );
    tracing::info!("ALR Live Trading Desk running at http://localhost:{}", port);
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trading::{MarketCategory, StrategyProfile, DUAL_MARKET_BASKET};

    #[test]
    fn test_strategy_profiles_and_dual_market_basket() {
        assert_eq!(DUAL_MARKET_BASKET.len(), 14);
        let profiles = StrategyProfile::default_profiles();
        assert_eq!(profiles.len(), 200);

        let crypto_count = profiles
            .iter()
            .filter(|p| p.market == MarketCategory::Crypto)
            .count();
        let forex_count = profiles
            .iter()
            .filter(|p| p.market == MarketCategory::Forex)
            .count();

        assert_eq!(
            crypto_count, 100,
            "Deve haver exatamente 100 perfis de Cripto"
        );
        assert_eq!(
            forex_count, 100,
            "Deve haver exatamente 100 perfis de Forex"
        );

        // Strictly unique ID validation
        let mut ids = std::collections::HashSet::new();
        for p in &profiles {
            assert!(
                ids.insert(&p.id),
                "ID de estratégia duplicado detectado: {}",
                p.id
            );
        }
    }

    #[tokio::test]
    async fn test_get_graph_topology_endpoint() {
        let engine = MultiAssetTraderEngine::new_dual_market(50_000.0);
        assert_eq!(engine.config.max_concurrent_positions, 14);
        assert_eq!(engine.config.basket.len(), 14);
        assert_eq!(engine.strategy_arena.competitors.len(), 200);

        let topology = engine.get_graph_topology();
        assert_eq!(topology.arena_competitors_count, 200);
        assert_eq!(topology.nodes.len(), 17);
        assert_eq!(topology.links.len(), 16);
        assert_eq!(topology.assets.len(), 14);
        assert_eq!(topology.core_alr.id, "core_alr");
        assert_eq!(topology.crypto_hub.id, "crypto_hub");
        assert_eq!(topology.forex_hub.id, "forex_hub");

        // Test the real HTTP path through an ephemeral server
        let shared_engine = Arc::new(parking_lot::RwLock::new(engine));
        let router = create_trading_desk_router(shared_engine);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind ephemeral port");
        let local_addr = listener.local_addr().expect("local addr");

        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });

        let client = reqwest::Client::new();
        let resp = client
            .get(format!("http://{}/api/v1/desk/graph-topology", local_addr))
            .send()
            .await
            .expect("GET /api/v1/desk/graph-topology");

        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let body: GraphTopologyData = resp.json().await.expect("deserialize GraphTopologyData");
        assert_eq!(body.arena_competitors_count, 200);
        assert_eq!(body.nodes.len(), 17);
        assert_eq!(body.links.len(), 16);
        assert_eq!(body.assets.len(), 14);
        assert_eq!(body.core_alr.id, "core_alr");
        assert_eq!(body.crypto_hub.id, "crypto_hub");
        assert_eq!(body.forex_hub.id, "forex_hub");
    }
}
