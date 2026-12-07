//! Local integration harness: real Axum game endpoint and embedded JS renderer.
//! The isolated server never opens user databases or accesses external services.

#[tokio::test]
#[ignore = "requires Node.js; run explicitly to exercise live renderer decisions"]
async fn live_playground_game_renderer() {
    use alr_cli::games_api::handle_game_step;
    use axum::{routing::post, Router};
    use std::{path::Path, process::Command};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind test server");
    let address = listener.local_addr().expect("test address");
    let router = Router::new().route("/api/v1/games/:game/step", post(handle_game_step));
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve game API");
    });
    let result = tokio::task::spawn_blocking(move || {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let result = Command::new("node")
            .current_dir(&root)
            .env("ALR_TEST_GAME_API", format!("http://{address}"))
            .args([
                "--test",
                "--test-name-pattern=live Rust HTTP",
                "scripts/test_playground_games.mjs",
            ])
            .status()
            .expect("run Node.js renderer tests");
        if result.success() && std::env::var("ALR_LIVE_BROWSER").as_deref() == Ok("1") {
            Command::new("node")
                .current_dir(root)
                .env("ALR_TEST_GAME_API", format!("http://{address}"))
                .arg("scripts/smoke_playground_browser.mjs")
                .status()
                .expect("run live Chromium renderer tests")
        } else {
            result
        }
    })
    .await;
    server.abort();
    assert!(result.expect("renderer task").success());
}
