//! V5 Learning Lab MVP end-to-end integration tests (§22).
//!
//! Exercises the real HTTP router workflow:
//! `status -> baseline -> add-example -> train -> compile -> activate -> evaluate -> reload -> reset`
//! under an isolated demo namespace and verifies persistence across store reload.

use alr_cli::playground_server::JevPlaygroundServer;
use serde_json::{json, Value};
use std::path::PathBuf;

fn temp_data_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("alr-v5-ll-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn learning_lab_complete_lifecycle_and_restart_reload() {
    let dir = temp_data_dir("e2e");
    // Hermetic: ambient `.env` credentials must not put the UI behind a login wall.
    std::env::remove_var("ALR_PLAYGROUND_PASSWORD");
    std::env::remove_var("ALR_API_KEY");
    let srv = JevPlaygroundServer::with_data_dir(0, &dir);
    let app = srv.create_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{}", addr);
    let client = reqwest::Client::new();

    // 1. UI HTML contains Learning Lab view.
    let html = client
        .get(format!("{base}/"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("id=\"view-learning_lab\""));
    assert!(html.contains("/api/v1/learning-lab/train"));

    // 2. Cold baseline on held-out validation.
    let base_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/baseline"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let baseline_acc = base_res["validation_accuracy"].as_f64().unwrap();
    assert!(base_res["validation_total"].as_u64().unwrap() >= 10);

    // 3. Add a custom example, train sparse student, compile, validate, and activate.
    let add_res = client
        .post(format!("{base}/api/v1/learning-lab/add-example"))
        .json(&json!({
            "text": "My return refund still has not appeared on my checking statement",
            "label": "Refund_not_showing_up"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(add_res.status(), 200);

    let train_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/train"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(train_res["onnx_calls"].as_u64(), Some(0));

    let comp_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/compile"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(comp_res["compiled_skills"].as_u64().unwrap() >= 4);

    let act_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/activate"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let active_count = act_res["active_skills_count"].as_u64().unwrap();
    assert!(active_count >= 4);

    // 4. Evaluate on held-out validation + OOS probes before reload.
    let eval_before: Value = client
        .post(format!("{base}/api/v1/learning-lab/evaluate"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let trained_acc = eval_before["validation_accuracy"].as_f64().unwrap();
    assert!(
        trained_acc >= baseline_acc,
        "trained ({trained_acc}) should match or beat cold baseline ({baseline_acc})"
    );
    assert_eq!(eval_before["action_authorized"].as_bool(), Some(false));

    // 5. Simulate restart via disk reload and confirm single-query & batch evaluation still work.
    let reload_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/reload"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reload_res["reloaded"].as_bool(), Some(true));
    assert_eq!(
        reload_res["active_skills_count"].as_u64(),
        Some(active_count)
    );

    let single_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/evaluate"))
        .json(&json!({ "text": "Please cancel my pending wire transfer right now" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(single_res["intent"].as_str(), Some("cancel_transfer"));
    assert_eq!(
        single_res["envelope"]["action_authorized"].as_bool(),
        Some(false)
    );

    // 5b. V6 Learning Lab V2 inspect endpoint exposes timeline, compression bytes, and resources.
    let inspect_res: Value = client
        .get(format!("{base}/api/v1/learning-lab/inspect"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(inspect_res["lab_version"].as_str(), Some("v2"));
    assert_eq!(
        inspect_res["resources"]["action_authorized"].as_bool(),
        Some(false)
    );
    assert_eq!(inspect_res["resources"]["onnx_calls"].as_u64(), Some(0));
    assert!(
        inspect_res["resources"]["compressed_int8_binary_bytes"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(inspect_res["timeline"].as_array().unwrap().len() >= 5);

    // 6. Reset clears compiled artifacts cleanly back to cold-start seed.
    let reset_res: Value = client
        .post(format!("{base}/api/v1/learning-lab/reset"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(reset_res["reset"].as_bool(), Some(true));
    assert_eq!(reset_res["status"]["active_skills_count"].as_u64(), Some(0));

    let _ = std::fs::remove_dir_all(&dir);
}
