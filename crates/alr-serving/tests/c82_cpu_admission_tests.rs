//! Real REST/MCP wiring, with no learned model or privileged mutation.
use alr_serving::{AppState, CalibrationMode, Permission, PrincipalConfig, ServeConfig};
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tower::ServiceExt;

const KEY: &str = "c82-fixture-reader-0123456789abcdef";

async fn call(
    router: &Router,
    path: &str,
    key: Option<&str>,
    payload: Value,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method("POST")
        .uri(path)
        .header("content-type", "application/json");
    if let Some(key) = key {
        req = req.header("authorization", format!("Bearer {key}"));
    }
    let response = router
        .clone()
        .oneshot(req.body(Body::from(payload.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn c82_rest_and_mcp_only_schedule_authenticated_inference() {
    let tmp = tempfile::tempdir().unwrap();
    let config = ServeConfig {
        data_dir: tmp.path().join("runtime"),
        calibration: CalibrationMode::Off,
        principals: vec![PrincipalConfig {
            actor: "fixture-reader".into(),
            tenant: "default".into(),
            api_key: Some(KEY.into()),
            key_sha256: None,
            permissions: vec![Permission::Infer],
            automated: false,
        }],
        max_concurrent_requests: 2,
        ..Default::default()
    };
    let state = Arc::new(AppState::new(config).unwrap());
    state.warm_up().unwrap();
    let router = alr_serving::rest::router(state.clone());
    let payload = json!({"state":"The card is blocked.", "proposition":"The card is blocked"});
    assert_eq!(
        call(&router, "/v1/dynamic/noul", None, payload.clone())
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(state.http.snapshot()["cpu_jobs"]["submitted"], 0);
    let (status, rest) = call(&router, "/v1/dynamic/noul", Some(KEY), payload.clone()).await;
    assert_eq!(status, StatusCode::OK, "{rest}");
    assert_eq!(rest["action_authorized"], false);
    let (status,mcp) = call(&router,"/mcp",Some(KEY),json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"alr.dynamic.noul","arguments":payload}})).await;
    assert_eq!(status, StatusCode::OK, "{mcp}");
    assert_eq!(mcp["result"]["action_authorized"], false);
    assert!(rest["decision_state"].is_string());
    assert_eq!(mcp["result"]["decision_state"], rest["decision_state"]);
    assert_eq!(mcp["result"]["p_true"], rest["p_true"]);
    let before = state.http.snapshot()["cpu_jobs"].clone();
    assert_eq!(
        before,
        json!({"submitted":2,"queued":0,"running":0,"completed":2,"cancelled_before_start":0,"panicked":0})
    );
    let (_,denied)=call(&router,"/mcp",Some(KEY),json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"alr.artifacts.capabilities.approve","arguments":{}}})).await;
    assert!(denied["error"].is_object());
    let (status, ping) = call(
        &router,
        "/mcp",
        Some(KEY),
        json!({"jsonrpc":"2.0","id":3,"method":"ping"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ping["result"], json!({}));
    assert_eq!(state.http.snapshot()["cpu_jobs"], before);
}
