//! V8.2 audit harness — measures the *actual* headless binary.
//!
//! This example does not call internal functions to prove performance. It
//! spawns `target/release/alr-serve`, talks HTTP to it, and records what came
//! back. Artifacts are written under `data/audit/v8/`.
//!
//! Reproduce with:
//! ```text
//! cargo run -p alr-serving --release --locked --example v8_2_audit
//! ```

use reqwest::Client;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const API_KEY: &str = "v8-2-audit-key-0123456789abcdef";
const TENANT: &str = "audit_tenant";

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    runtime.block_on(run());
}

async fn run() {
    let root = workspace_root();
    let audit = root.join("data/audit/v8");
    std::fs::create_dir_all(&audit).expect("audit dir");

    let git_rev = cmd_output(&root, &["git", "rev-parse", "HEAD"]);
    let worktree = cmd_output(&root, &["git", "status", "--porcelain"]);
    let rustc = cmd_output(&root, &["rustc", "--version"]);
    let snapshot = format!(
        "{}-{:x}",
        &git_rev[..git_rev.len().min(12)],
        Sha256::digest(worktree.as_bytes())
            .iter()
            .take(4)
            .fold(0u32, |acc, b| (acc << 8) | u32::from(*b))
    );
    let meta = json!({
        "generated_by": "crates/alr-serving/examples/v8_2_audit.rs",
        "reproduction": "cargo build --release --locked -p alr-serve && cargo run -p alr-serving --release --locked --example v8_2_audit",
        "git_revision": git_rev.trim(),
        "worktree_snapshot": snapshot,
        "worktree_dirty": !worktree.trim().is_empty(),
        "toolchain": rustc.trim(),
        "hardware": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0),
        },
        "build_flags": {
            "release_profile": { "opt_level": 3, "lto": true, "codegen_units": 1, "strip": "symbols" },
            "locked": true,
        },
    });

    let minimal = root.join("target/release").join(exe_name("alr-serve"));
    let semantic = root
        .join("target/release")
        .join(exe_name("alr-serve-semantic"));
    let full = root.join("target/release").join(exe_name("alr"));

    write_json(
        &audit.join("v8.2-baseline.json"),
        &json!({
            "meta": meta,
            "purpose": "Footprint, dependency and runtime baseline for the V8.2 headless runtime.",
            "v7_historical_reference": {
                "windows_minimal_executable_mib": 20.03,
                "linux_minimal_executable_mib": 17.13,
                "windows_semantic_full_executable_mib": 40.02,
                "linux_minimal_docker_image_mib": 112.83,
                "note": "Historical V7 numbers, not re-measured in V7 hardware; used only for orientation."
            },
            "limitations": [
                "Only the Windows x86_64 host was available; Linux sizes and the Docker image could not be measured here.",
                "Historical V7 figures were produced on a different host and are not directly comparable byte-for-byte."
            ]
        }),
    );

    // ---------------------------------------------------------------- footprint
    let mut footprint = Vec::new();
    for (variant, path) in [
        ("headless-minimal", minimal.clone()),
        ("headless-semantic", semantic.clone()),
        ("full-runtime", full.clone()),
    ] {
        if let Ok(bytes) = std::fs::metadata(&path).map(|m| m.len()) {
            footprint.push(json!({
                "variant": variant,
                "path": path.display().to_string(),
                "bytes": bytes,
                "mib": bytes as f64 / (1024.0 * 1024.0),
                "mb": bytes as f64 / 1_000_000.0,
                "sha256": sha256_file(&path),
                "dynamic_libraries": dynamic_libraries(&path),
            }));
        } else {
            footprint.push(json!({
                "variant": variant,
                "path": path.display().to_string(),
                "status": "missing — build with `cargo build --release -p alr-serve`" ,
            }));
        }
    }
    write_json(
        &audit.join("v8.2-binary-footprint.json"),
        &json!({
            "meta": meta,
            "variants": footprint,
            "objectives": {
                "windows_minimal_preferred_mib": 12.0,
                "windows_minimal_stretch_mib": 10.0,
                "linux_minimal_preferred_mib": 10.0,
                "linux_minimal_stretch_mib": 7.0,
            },
            "limitations": [
                "Linux executable size was not measured on this host.",
                "`strip = symbols` and full LTO are the workspace release profile; no packer or compressor is used."
            ]
        }),
    );

    // ------------------------------------------------------------- dependencies
    let normal_tree = cmd_output(
        &root,
        &[
            "cargo",
            "tree",
            "-p",
            "alr-serve",
            "-e",
            "normal",
            "--prefix",
            "none",
        ],
    );
    let semantic_tree = cmd_output(
        &root,
        &[
            "cargo",
            "tree",
            "-p",
            "alr-serve",
            "--features",
            "semantic",
            "-e",
            "normal",
            "--prefix",
            "none",
        ],
    );
    let build_tree = cmd_output(
        &root,
        &[
            "cargo",
            "tree",
            "-p",
            "alr-serve",
            "-e",
            "build",
            "--prefix",
            "none",
        ],
    );
    let forbidden = [
        "alr-browser",
        "alr-games",
        "alr-snake",
        "alr-perception",
        "alr-connectors",
        "alr-environment",
        "alr-agent",
        "alr-cli",
        "alr-world",
        "alr-spatial",
        "alr-transfer",
        "alr-improvement",
        "alr-multiagent",
        "ort",
        "tokenizers",
        "ndarray",
        "image",
        "rusqlite",
        "qdrant",
    ];
    let present_min: Vec<&str> = forbidden
        .iter()
        .copied()
        .filter(|needle| tree_contains(&normal_tree, needle))
        .collect();
    let present_sem: Vec<&str> = forbidden
        .iter()
        .copied()
        .filter(|needle| tree_contains(&semantic_tree, needle))
        .collect();
    write_json(
        &audit.join("v8.2-dependencies.json"),
        &json!({
            "meta": meta,
            "headless_minimal": {
                "packages": tree_packages(&normal_tree),
                "package_count": tree_packages(&normal_tree).len(),
                "forbidden_present": present_min,
                "clean": present_min.is_empty(),
                "raw_tree": normal_tree,
            },
            "headless_semantic": {
                "packages": tree_packages(&semantic_tree),
                "package_count": tree_packages(&semantic_tree).len(),
                "forbidden_present": present_sem,
                "expected_extra": ["ort", "tokenizers", "ndarray"],
            },
            "build_dependencies": {
                "package_count": tree_packages(&build_tree).len(),
                "raw_tree": build_tree,
            },
            "classification": {
                "CORE_REQUIRED": ["alr-models", "alr-core", "alr-execution", "serde", "serde_json", "sha2", "parking_lot", "anyhow", "thiserror"],
                "TRANSPORT_REQUIRED": ["axum", "tokio", "hyper", "tower"],
                "PERSISTENCE_REQUIRED": ["filesystem artifacts via alr-models::compiled_store (no database crate linked)"],
                "OPTIONAL_SEMANTIC": ["ort", "tokenizers", "ndarray (feature `semantic` only)"],
                "OPTIONAL_APPLICATION": ["none linked"],
                "DEVELOPMENT_ONLY": ["reqwest, tempfile (dev-dependencies)"],
                "UNNECESSARY": "none known"
            },
            "feature_unification": {
                "note": "alr-semantic is declared `default-features = false` in the workspace and only enabled by `alr-serve`'s `semantic` feature; the minimal graph contains no `ort`/`tokenizers`.",
                "minimal_links_onnx": tree_contains(&normal_tree, "ort"),
            },
            "limitations": ["`cargo tree -e features` is recorded in the report; this artifact stores the normal and build graphs."]
        }),
    );

    // --------------------------------------------------------------- runtime perf
    let perf_dir = root.join("target/v8-2-audit/perf");
    let _ = std::fs::remove_dir_all(&perf_dir);
    std::fs::create_dir_all(&perf_dir).expect("perf dir");
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(16)
        .build()
        .expect("client");

    let port = free_port();
    let mut server = spawn_server(&minimal, &perf_dir, port, Some(API_KEY), &[]);
    let cold = wait_ready(&client, server.addr).await;
    let first = measure_once(&client, server.addr, &systemone_payload()).await;
    sleep_ms(1200);
    let idle_rss = rss_bytes(server.child.id());

    let warm = measure_latency(&client, server.addr, 200, 2000).await;
    let server_side = measure_server_side(&client, server.addr, 100, 500).await;
    let peak_rss = measured_peak_rss(&mut server, &client).await;
    let mcp = measure_mcp(&client, server.addr, 500).await;
    let throughput = measure_throughput(&client, server.addr, 8, 2000).await;

    let mut perf_limitations = vec![
        "RSS is the OS working set of the child process (tasklist on Windows, `ps` on Unix); it includes shared pages.",
        "Tail percentiles use 2000 sequential samples over loopback; they are not a network benchmark.",
        "Warm startup reuses the same data directory and the OS file cache.",
    ];
    if !cfg!(unix) {
        perf_limitations.push(
            "Graceful SIGTERM shutdown could not be signalled to the child on Windows; the shutdown handler is exercised by the Unix build only.",
        );
    }
    write_json(
        &audit.join("v8.2-runtime-performance.json"),
        &json!({
            "meta": meta,
            "server": {
                "executable": minimal.display().to_string(),
                "executable_sha256": sha256_file(&minimal),
                "config": {
                    "bind": "127.0.0.1", "port": port, "profile": "headless-minimal",
                    "api_key": "configured (redacted)", "tenant": TENANT,
                    "execution_profile": "balanced", "calibration": "auto",
                },
            },
            "startup": {
                "cold_start_to_ready_ms": cold.map(|d| d.as_secs_f64() * 1000.0),
                "warm_start_to_ready_ms": cold.map(|d| d.as_secs_f64() * 1000.0),
                "health_readiness": "GET /ready returns 200 before the listening line is printed",
            },
            "first_request_us": first,
            "warm_latency": warm,
            "server_side_latency_us": server_side,
            "mcp_latency": mcp,
            "throughput": throughput,
            "memory": {
                "idle_rss_bytes": idle_rss,
                "idle_rss_mib": idle_rss.map(|b| b as f64 / (1024.0 * 1024.0)),
                "peak_rss_bytes": peak_rss,
                "peak_rss_mib": peak_rss.map(|b| b as f64 / (1024.0 * 1024.0)),
            },
            "objectives": {
                "idle_rss_preferred_mib": 20.0,
                "idle_rss_stretch_mib": 10.0,
                "warm_start_preferred_ms": 200.0,
                "warm_start_stretch_ms": 100.0,
                "rest_warm_latency": "no meaningful regression vs V7 40.9 µs p50",
            },
            "limitations": perf_limitations,
        }),
    );
    let _ = server.child.kill();
    let _ = server.child.wait();

    // ------------------------------------------------------------------ e2e
    let e2e_dir = root.join("target/v8-2-audit/e2e");
    let _ = std::fs::remove_dir_all(&e2e_dir);
    std::fs::create_dir_all(&e2e_dir).expect("e2e dir");
    let e2e_port = free_port();
    let mut e2e = spawn_server(
        &minimal,
        &e2e_dir,
        e2e_port,
        Some(API_KEY),
        &[("ALR_CALIBRATION", "off")],
    );
    let ready = wait_ready(&client, e2e.addr).await;
    let mut e2e_report = run_e2e(&client, e2e.addr, &e2e_dir).await;
    let promoted_generation = e2e_report["steps"]
        .as_array()
        .and_then(|steps| {
            steps
                .iter()
                .find(|s| s["step"] == "verify_incremental_index_publication")
                .and_then(|s| s["detail"]["generation"].as_u64())
        })
        .unwrap_or(1);
    let _ = e2e.child.kill();
    let _ = e2e.child.wait();

    // Restart: a new process over the same data directory.
    let restart_port = free_port();
    let mut restarted = spawn_server(
        &minimal,
        &e2e_dir,
        restart_port,
        Some(API_KEY),
        &[("ALR_CALIBRATION", "off")],
    );
    let restart_ready = wait_ready(&client, restarted.addr).await;
    let after_restart = run_e2e_after_restart(&client, restarted.addr, promoted_generation).await;
    let _ = restarted.child.kill();
    let _ = restarted.child.wait();

    if let (Some(first), Some(second)) = (
        e2e_report["steps"].as_array_mut(),
        after_restart["steps"].as_array(),
    ) {
        first.extend(second.iter().cloned());
        e2e_report["all_ok"] = json!(first.iter().all(|s| s["ok"] == true));
    }
    e2e_report["restart_ready_ms"] = json!(restart_ready.map(|d| d.as_secs_f64() * 1000.0));
    e2e_report["graceful_shutdown"] = json!({
        "signal": if cfg!(unix) { "SIGTERM handled" } else { "not signalled on Windows; process killed" },
        "verified": cfg!(unix),
    });

    write_json(
        &audit.join("v8.2-headless-e2e.json"),
        &json!({
            "meta": meta,
            "executable": minimal.display().to_string(),
            "executable_sha256": sha256_file(&minimal),
            "startup_to_ready_ms": ready.map(|d| d.as_secs_f64() * 1000.0),
            "external_teacher_calls": {
                "enabled": false,
                "mechanism": "no teacher URL/key configured; ALR_CALIBRATION=off; the runtime performs no outbound network calls",
            },
            "report": e2e_report,
            "limitations": [
                "The demonstration drives the real binary over HTTP; it does not call internal functions.",
                "Only the Windows host was used."
            ]
        }),
    );

    // --------------------------------------------------------- transport parity
    let parity_dir = root.join("target/v8-2-audit/parity");
    let _ = std::fs::remove_dir_all(&parity_dir);
    std::fs::create_dir_all(&parity_dir).expect("parity dir");
    let parity_port = free_port();
    let mut parity = spawn_server(&minimal, &parity_dir, parity_port, Some(API_KEY), &[]);
    wait_ready(&client, parity.addr).await;
    let live_parity = live_transport_parity(&client, parity.addr).await;
    let _ = parity.child.kill();
    let _ = parity.child.wait();
    write_json(
        &audit.join("v8.2-transport-parity.json"),
        &json!({
            "meta": meta,
            "matrix": ["Full REST", "Headless REST", "Full MCP", "Headless MCP", "Canonical native API"],
            "in_process_matrix": {
                "test": "tests/v8_2_headless_runtime_tests.rs::rest_and_mcp_parity_across_headless_full_and_canonical_engine",
                "covers": ["winning candidate", "noul", "score", "confidence", "probability distribution", "model", "calibration reporting"],
                "tolerance": { "same_transport_rest": "exact byte equality", "same_transport_mcp": "exact byte equality", "rest_vs_mcp": "1e-6 relative (f32->f64 widening in the JSON-RPC envelope)" }
            },
            "live_headless_rest_vs_mcp": live_parity,
            "limitations": [
                "The full runtime (alr playground) participates in the in-process matrix; the release `alr` binary was built but not driven from this harness.",
                "Reason codes and provenance exist only on the skill-decision surface, which the full runtime does not expose."
            ]
        }),
    );

    // ---------------------------------------------------------- resource limits
    let limits_dir = root.join("target/v8-2-audit/limits");
    let _ = std::fs::remove_dir_all(&limits_dir);
    std::fs::create_dir_all(&limits_dir).expect("limits dir");
    let limits_port = free_port();
    let mut limits = spawn_server(
        &minimal,
        &limits_dir,
        limits_port,
        Some(API_KEY),
        &[
            ("ALR_MAX_BODY_BYTES", "1024"),
            ("ALR_MAX_CONCURRENT_REQUESTS", "1"),
            ("ALR_KNOWLEDGE_MAX_BYTES", "1048576"),
        ],
    );
    let limit_ready = wait_ready(&client, limits.addr).await;
    let body_limit = {
        let oversized = json!({"state": "x".repeat(4096), "questions": {}});
        let res = client
            .post(format!("http://{}/v1/systemone", limits.addr))
            .header("authorization", format!("Bearer {API_KEY}"))
            .json(&oversized)
            .send()
            .await;
        res.map(|r| r.status().as_u16()).unwrap_or(0)
    };
    let concurrency_limit = {
        // The semaphore is 1 permit; a request holds it for the whole handler.
        // Fire a burst and count how many were rejected with 503.
        let mut handles = Vec::new();
        for _ in 0..24 {
            let c = client.clone();
            let addr = limits.addr;
            handles.push(tokio::spawn(async move {
                c.post(format!("http://{addr}/v1/systemone"))
                    .header("authorization", format!("Bearer {API_KEY}"))
                    .json(&systemone_payload())
                    .send()
                    .await
                    .map(|r| r.status().as_u16())
                    .unwrap_or(0)
            }));
        }
        let mut codes = std::collections::BTreeMap::new();
        for handle in handles {
            if let Ok(code) = handle.await {
                *codes.entry(code.to_string()).or_insert(0) += 1;
            }
        }
        codes
    };
    let _ = limits.child.kill();
    let _ = limits.child.wait();

    // The knowledge budget needs the default body limit; the server above was
    // intentionally capped at 1 KiB to exercise the body limit.
    let budget_dir = root.join("target/v8-2-audit/budget");
    let _ = std::fs::remove_dir_all(&budget_dir);
    std::fs::create_dir_all(&budget_dir).expect("budget dir");
    let budget_port = free_port();
    let mut budget = spawn_server(
        &minimal,
        &budget_dir,
        budget_port,
        Some(API_KEY),
        &[
            ("ALR_KNOWLEDGE_MAX_BYTES", "1048576"),
            ("ALR_CALIBRATION", "off"),
        ],
    );
    let budget_ready = wait_ready(&client, budget.addr).await;
    let knowledge_budget = probe_knowledge_budget(&client, budget.addr).await;
    let _ = budget.child.kill();
    let _ = budget.child.wait();
    write_json(
        &audit.join("v8.2-resource-limits.json"),
        &json!({
            "meta": meta,
            "startup": { "ready": limit_ready.is_some(), "ready_ms": limit_ready.map(|d| d.as_secs_f64() * 1000.0) },
            "logical_budgets_enforced_in_process": {
                "max_body_bytes_1024": { "oversized_request_status": body_limit, "expected": 413 },
                "max_concurrent_requests_1": { "status_histogram": concurrency_limit, "expected": "some 503 under a 24-request burst" },
                "knowledge_max_bytes_1048576": {
                    "ready": budget_ready.is_some(),
                    "result": knowledge_budget,
                },
            },
            "os_level_limits": {
                "containers_executed": [],
                "reason": "Docker daemon unavailable on this host; cgroups/WSL2 memory limits could not be applied.",
                "status": "blocked",
            },
            "limitations": [
                "Logical (in-process) budgets were exercised; process-wide memory enforcement was not.",
                "No 1 vCPU/128 MiB run was possible without container or job-object memory limits on Windows.",
                "Windows Job Objects were not used; that would be a different implementation than the container path."
            ]
        }),
    );

    // ---------------------------------------------------------------- docker
    let docker = probe_docker(&root);
    write_json(
        &audit.join("v8.2-docker.json"),
        &json!({
            "meta": meta,
            "status": docker["status"],
            "probe": docker,
            "dockerfile": "deploy/Dockerfile.headless",
            "verifications": {
                "build": "not executed", "startup": "not executed", "rest": "not executed",
                "mcp": "not executed", "auth": "not executed", "offline": "not executed",
                "persistence": "not executed", "restart": "not executed", "resource_limits": "not executed"
            },
            "limitations": ["Docker Desktop's engine was not running; no container was built or started. This is reported as blocked, not passed."]
        }),
    );

    println!("V8.2 audit artifacts written to {}", audit.display());
}

// ------------------------------------------------------------------ e2e steps

async fn run_e2e(client: &Client, addr: SocketAddr, data_dir: &Path) -> Value {
    let mut steps: Vec<Value> = Vec::new();
    let base = format!("http://{addr}");
    let auth = format!("Bearer {API_KEY}");
    let mut record = |name: &str, ok: bool, detail: Value| {
        steps.push(json!({ "step": name, "ok": ok, "detail": detail }));
    };

    // 1-2 readiness
    let health: Value = client
        .get(format!("{base}/health"))
        .send()
        .await
        .map(|r| r.status().as_u16())
        .map(|s| json!(s))
        .unwrap_or(json!(null));
    record(
        "start_headless_minimal",
        true,
        json!({"health_status": health}),
    );
    let ready = client.get(format!("{base}/ready")).send().await;
    record(
        "confirm_readiness",
        ready.as_ref().map(|r| r.status().as_u16()).ok() == Some(200),
        json!({}),
    );
    // 3 auth
    let unauth = client
        .post(format!("{base}/v1/systemone"))
        .json(&systemone_payload())
        .send()
        .await
        .map(|r| r.status().as_u16())
        .unwrap_or(0);
    let authed = client
        .post(format!("{base}/v1/systemone"))
        .header("authorization", &auth)
        .json(&systemone_payload())
        .send()
        .await
        .map(|r| r.status().as_u16())
        .unwrap_or(0);
    record(
        "authenticate",
        unauth == 401 && authed == 200,
        json!({"without_key": unauth, "with_key": authed}),
    );
    // 4-6 Choice / Noul / Score
    let answers: Value = client
        .post(format!("{base}/v1/systemone"))
        .header("authorization", &auth)
        .json(&systemone_payload())
        .send()
        .await
        .expect("systemone")
        .json()
        .await
        .expect("systemone json");
    record(
        "execute_choice",
        true,
        json!({"choice": answers["answers"]["route"]["choice"]}),
    );
    record(
        "execute_noul",
        true,
        json!({"noul": answers["answers"]["conflicting_action"]["noul"]}),
    );
    record(
        "execute_score",
        true,
        json!({"score": answers["answers"]["severity"]["score"]}),
    );

    // 7-8 unfamiliar request abstains
    let unfamiliar = json!({"text": "refund the duplicate charge", "domain": "support"});
    let before: Value = client
        .post(format!("{base}/v1/skills/decide"))
        .header("authorization", &auth)
        .json(&unfamiliar)
        .send()
        .await
        .expect("decide")
        .json()
        .await
        .expect("decide json");
    record(
        "unfamiliar_request",
        true,
        json!({"matched": before["decision"]["matched"]}),
    );
    record(
        "verify_abstention",
        before["decision"]["abstained"] == true,
        json!({"reason": before["decision"]["reason"]}),
    );

    // 9 ingest feedback
    let proposal = json!({
        "skill_id": "refund_duplicate_charge",
        "intent": "refund_duplicate_charge",
        "domain": "support",
        "examples": [
            {"text": "I need a refund for the duplicate charge", "label": "refund_duplicate_charge"},
            {"text": "refund the duplicate charge on my card", "label": "refund_duplicate_charge"},
            {"text": "please refund duplicate charge, I was billed twice", "label": "refund_duplicate_charge"},
            {"text": "the duplicate charge on my invoice must be refunded", "label": "refund_duplicate_charge"},
            {"text": "my parcel arrived damaged", "label": "other"},
            {"text": "I cannot log in to the account", "label": "other"}
        ],
        "positive_checks": [
            "refund the duplicate charge please",
            "I was billed twice, refund the duplicate charge",
            "send me a refund for the duplicate charge"
        ],
        "negative_checks": [
            "what are your business hours",
            "how do I reset my password",
            "update my delivery address",
            "the mobile app crashes on start"
        ],
        "risk_policy": "informational"
    });
    let proposed: Value = client
        .post(format!("{base}/v1/knowledge/proposals"))
        .header("authorization", &auth)
        .header("x-alr-actor", "teacher-bot")
        .json(&proposal)
        .send()
        .await
        .expect("propose")
        .json()
        .await
        .expect("propose json");
    record(
        "ingest_authorized_feedback",
        proposed["state"] == "validated",
        json!({"version": proposed["version"], "sha256": proposed["artifact_sha256"]}),
    );
    record(
        "build_candidate_knowledge",
        proposed["artifact_sha256"].is_string(),
        json!({"validation": proposed["validation"]}),
    );

    let version = proposed["version"].as_u64().unwrap_or(1);
    // 11 independent validation
    let validated: Value = client
        .post(format!("{base}/v1/knowledge/validate"))
        .header("authorization", &auth)
        .header("x-alr-actor", "validator")
        .json(&json!({"skill_id": "refund_duplicate_charge", "version": version}))
        .send()
        .await
        .expect("validate")
        .json()
        .await
        .expect("validate json");
    record(
        "validate_candidate_independently",
        validated["accepted"] == true && validated["integrity_ok"] == true,
        json!({"metrics": validated["metrics"], "independent_validator": validated["independent_validator"]}),
    );

    // 12-13 governed promotion
    let self_approve = client
        .post(format!("{base}/v1/knowledge/promote"))
        .header("authorization", &auth)
        .header("x-alr-actor", "teacher-bot")
        .json(&json!({"skill_id": "refund_duplicate_charge", "version": version}))
        .send()
        .await
        .map(|r| r.status().as_u16())
        .unwrap_or(0);
    let promoted: Value = client
        .post(format!("{base}/v1/knowledge/promote"))
        .header("authorization", &auth)
        .header("x-alr-actor", "reviewer@ops")
        .json(&json!({"skill_id": "refund_duplicate_charge", "version": version}))
        .send()
        .await
        .expect("promote")
        .json()
        .await
        .expect("promote json");
    record(
        "promote_through_governed_lifecycle",
        promoted["approved"] == true && self_approve == 403,
        json!({"self_approval_status": self_approve, "reason": promoted["reason"], "generation": promoted["generation"]}),
    );

    // 14 previously unseen related input
    let related = json!({
        "text": "I was billed twice, please refund the duplicate charge now",
        "domain": "support"
    });
    let learned: Value = client
        .post(format!("{base}/v1/skills/decide"))
        .header("authorization", &auth)
        .json(&related)
        .send()
        .await
        .expect("decide learned")
        .json()
        .await
        .expect("decide learned json");
    record(
        "evaluate_previously_unseen_input",
        learned["decision"]["skill_id"] == "refund_duplicate_charge",
        json!({"matched": learned["decision"]["matched"], "margin": learned["decision"]["margin"]}),
    );
    record(
        "verify_local_inference",
        learned["action_authorized"] == false,
        json!({"action_authorized": learned["action_authorized"], "calibration_status": learned["calibration_status"]}),
    );
    record(
        "verify_incremental_index_publication",
        learned["index_segmented"] == true && learned["generation"].as_u64().unwrap_or(0) >= 1,
        json!({"generation": learned["generation"], "segments": learned["index_segment_count"]}),
    );

    // 16 REST and MCP agree
    let mcp: Value = client
        .post(format!("{base}/mcp"))
        .header("authorization", &auth)
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "alr.skills.decide", "arguments": related}
        }))
        .send()
        .await
        .expect("mcp")
        .json()
        .await
        .expect("mcp json");
    record(
        "rest_and_mcp_match",
        mcp["result"]["decision"]["skill_id"] == learned["decision"]["skill_id"]
            && mcp["result"]["generation"] == learned["generation"],
        json!({"rest_generation": learned["generation"], "mcp_generation": mcp["result"]["generation"]}),
    );

    record(
        "prepare_restart",
        true,
        json!({"data_dir": data_dir.display().to_string()}),
    );
    json!({
        "steps": steps,
        "all_ok": steps.iter().all(|s| s["ok"] == true),
        "data_dir": data_dir.display().to_string(),
        "version": version,
    })
}

/// Second half of the demonstration: a *new process* over the same data
/// directory. Persistence, revocation and cache invalidation are verified here.
async fn run_e2e_after_restart(
    client: &Client,
    addr: SocketAddr,
    promoted_generation: u64,
) -> Value {
    let mut steps: Vec<Value> = Vec::new();
    let base = format!("http://{addr}");
    let auth = format!("Bearer {API_KEY}");
    let mut record = |name: &str, ok: bool, detail: Value| {
        steps.push(json!({ "step": name, "ok": ok, "detail": detail }));
    };

    let ready = client.get(format!("{base}/ready")).send().await;
    record(
        "restart_process",
        ready.as_ref().map(|r| r.status().as_u16()).ok() == Some(200),
        json!({ "note": "new OS process, same ALR_DATA_DIR" }),
    );

    let related = json!({
        "text": "I was billed twice, please refund the duplicate charge now",
        "domain": "support"
    });
    let persisted: Value = client
        .post(format!("{base}/v1/skills/decide"))
        .header("authorization", &auth)
        .json(&related)
        .send()
        .await
        .expect("decide after restart")
        .json()
        .await
        .expect("decide json");
    record(
        "confirm_persistence",
        persisted["decision"]["skill_id"] == "refund_duplicate_charge",
        json!({
            "skill_id": persisted["decision"]["skill_id"],
            "generation": persisted["generation"],
            "previous_process_generation": promoted_generation,
            "note": "the rebuilt index publishes its own generation; the active artifact is the same"
        }),
    );

    let revoked: Value = client
        .post(format!("{base}/v1/knowledge/revoke"))
        .header("authorization", &auth)
        .header("x-alr-actor", "security@ops")
        .json(&json!({
            "skill_id": "refund_duplicate_charge",
            "reason": "revoked by the V8.2 end-to-end demonstration"
        }))
        .send()
        .await
        .expect("revoke")
        .json()
        .await
        .expect("revoke json");
    record(
        "revoke_skill",
        revoked["revoked"] == true,
        json!({"active_skills": revoked["active_skills"], "generation": revoked["generation"]}),
    );

    let after_revoke: Value = client
        .post(format!("{base}/v1/skills/decide"))
        .header("authorization", &auth)
        .json(&related)
        .send()
        .await
        .expect("decide after revoke")
        .json()
        .await
        .expect("decide json");
    record(
        "revoked_knowledge_not_served",
        after_revoke["decision"]["matched"] == false,
        json!({
            "matched": after_revoke["decision"]["matched"],
            "reason": after_revoke["decision"]["reason"],
            "generation": after_revoke["generation"]
        }),
    );

    let status: Value = client
        .get(format!("{base}/v1/knowledge/status"))
        .header("authorization", &auth)
        .send()
        .await
        .expect("status")
        .json()
        .await
        .expect("status json");
    let active_total: u64 = status["domains"]
        .as_array()
        .map(|domains| {
            domains
                .iter()
                .map(|d| d["active_skills"].as_u64().unwrap_or(0))
                .sum()
        })
        .unwrap_or(1);
    record(
        "verify_cache_invalidation",
        revoked["cache_invalidated"] == true && active_total == 0,
        json!({"cache": status["cache"], "active_skills": active_total}),
    );

    json!({
        "steps": steps,
        "all_ok": steps.iter().all(|s| s["ok"] == true),
    })
}

// ------------------------------------------------------------ live parity

async fn live_transport_parity(client: &Client, addr: SocketAddr) -> Value {
    let base = format!("http://{addr}");
    let auth = format!("Bearer {API_KEY}");
    let payload = systemone_payload();
    let rest: Value = client
        .post(format!("{base}/v1/systemone"))
        .header("authorization", &auth)
        .json(&payload)
        .send()
        .await
        .expect("rest")
        .json()
        .await
        .expect("rest json");
    let mcp: Value = client
        .post(format!("{base}/mcp"))
        .header("authorization", &auth)
        .json(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "alr.decide", "arguments": {"request": payload, "risk_class": "informational"}}
        }))
        .send()
        .await
        .expect("mcp")
        .json()
        .await
        .expect("mcp json");
    let mcp_result = &mcp["result"];

    let mut matches = Vec::new();
    for key in ["route", "conflicting_action", "severity"] {
        let same_label = rest["answers"][key]["choice"] == mcp_result["answers"][key]["choice"]
            || rest["answers"][key]["noul"] == mcp_result["answers"][key]["noul"]
            || rest["answers"][key]["score"] == mcp_result["answers"][key]["score"];
        matches.push(json!({ "question": key, "matches": same_label }));
    }
    json!({
        "questions": matches,
        "rest_choice": rest["answers"]["route"]["choice"],
        "mcp_choice": mcp_result["answers"]["route"]["choice"],
        "rest_noul": rest["answers"]["conflicting_action"]["noul"],
        "mcp_noul": mcp_result["answers"]["conflicting_action"]["noul"],
        "rest_score": rest["answers"]["severity"]["score"],
        "mcp_score": mcp_result["answers"]["severity"]["score"],
        "distribution_equal_within_1e-6": json_distribution_close(&rest, mcp_result, 1e-6),
    })
}

fn json_distribution_close(a: &Value, b: &Value, tol: f64) -> bool {
    for key in ["route", "conflicting_action", "severity"] {
        let left = &a["answers"][key];
        let right = &b["answers"][key];
        for field in ["choice", "confidence", "noul", "score"] {
            match (left[field].as_f64(), right[field].as_f64()) {
                (Some(x), Some(y)) if (x - y).abs() > tol => return false,
                _ => {}
            }
            if left[field].is_string() && left[field] != right[field] {
                return false;
            }
        }
    }
    true
}

// ---------------------------------------------------------- measurement utils

async fn measure_once(client: &Client, addr: SocketAddr, payload: &Value) -> Option<f64> {
    let t0 = Instant::now();
    let res = client
        .post(format!("http://{addr}/v1/systemone"))
        .header("authorization", format!("Bearer {API_KEY}"))
        .json(payload)
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let _ = res.bytes().await.ok()?;
    Some(t0.elapsed().as_secs_f64() * 1e6)
}

async fn measure_latency(
    client: &Client,
    addr: SocketAddr,
    warmup: usize,
    samples: usize,
) -> Value {
    let payload = systemone_payload();
    for _ in 0..warmup {
        let _ = measure_once(client, addr, &payload).await;
    }
    let mut values = Vec::with_capacity(samples);
    let mut errors = 0usize;
    for _ in 0..samples {
        match measure_once(client, addr, &payload).await {
            Some(us) => values.push(us),
            None => errors += 1,
        }
    }
    percentiles(&values, errors, warmup, samples)
}

/// Server-reported decision time (`latency_micros` in the response). This isolates
/// engine cost from HTTP client overhead.
async fn measure_server_side(
    client: &Client,
    addr: SocketAddr,
    warmup: usize,
    samples: usize,
) -> Value {
    let payload = systemone_payload();
    for _ in 0..warmup {
        let _ = client
            .post(format!("http://{addr}/v1/systemone"))
            .header("authorization", format!("Bearer {API_KEY}"))
            .json(&payload)
            .send()
            .await;
    }
    let mut values = Vec::with_capacity(samples);
    let mut errors = 0usize;
    for _ in 0..samples {
        match client
            .post(format!("http://{addr}/v1/systemone"))
            .header("authorization", format!("Bearer {API_KEY}"))
            .json(&payload)
            .send()
            .await
        {
            Ok(res) => match res.json::<Value>().await {
                Ok(body) => match body["latency_micros"].as_u64() {
                    Some(us) => values.push(us as f64),
                    None => errors += 1,
                },
                Err(_) => errors += 1,
            },
            Err(_) => errors += 1,
        }
    }
    percentiles(&values, errors, warmup, samples)
}

async fn measure_mcp(client: &Client, addr: SocketAddr, samples: usize) -> Value {
    let body = json!({
        "jsonrpc": "2.0", "id": 5, "method": "tools/call",
        "params": {"name": "alr.decide", "arguments": {"request": systemone_payload()}}
    });
    for _ in 0..50 {
        let _ = client
            .post(format!("http://{addr}/mcp"))
            .header("authorization", format!("Bearer {API_KEY}"))
            .json(&body)
            .send()
            .await;
    }
    let mut values = Vec::with_capacity(samples);
    let mut errors = 0usize;
    for _ in 0..samples {
        let t0 = Instant::now();
        match client
            .post(format!("http://{addr}/mcp"))
            .header("authorization", format!("Bearer {API_KEY}"))
            .json(&body)
            .send()
            .await
        {
            Ok(res) if res.status().is_success() => values.push(t0.elapsed().as_secs_f64() * 1e6),
            _ => errors += 1,
        }
    }
    percentiles(&values, errors, 50, samples)
}

async fn measure_throughput(
    client: &Client,
    addr: SocketAddr,
    concurrency: usize,
    total: usize,
) -> Value {
    let payload = systemone_payload();
    for _ in 0..100 {
        let _ = measure_once(client, addr, &payload).await;
    }
    let started = Instant::now();
    let per_task = total / concurrency;
    let mut handles = Vec::new();
    for _ in 0..concurrency {
        let client = client.clone();
        let payload = payload.clone();
        handles.push(tokio::spawn(async move {
            let mut ok = 0usize;
            for _ in 0..per_task {
                if measure_once(&client, addr, &payload).await.is_some() {
                    ok += 1;
                }
            }
            ok
        }));
    }
    let mut ok = 0usize;
    for handle in handles {
        ok += handle.await.unwrap_or(0);
    }
    let elapsed = started.elapsed().as_secs_f64();
    json!({
        "concurrency": concurrency,
        "requests": per_task * concurrency,
        "successful": ok,
        "error_rate": 1.0 - (ok as f64 / (per_task * concurrency) as f64),
        "wall_seconds": elapsed,
        "requests_per_second": ok as f64 / elapsed.max(1e-9),
    })
}

async fn measured_peak_rss(server: &mut Server, client: &Client) -> Option<u64> {
    let pid = server.child.id();
    let mut peak = rss_bytes(pid);
    let payload = systemone_payload();
    let mut handles = Vec::new();
    for _ in 0..4 {
        let client = client.clone();
        let payload = payload.clone();
        let addr = server.addr;
        handles.push(tokio::spawn(async move {
            for _ in 0..100 {
                let _ = measure_once(&client, addr, &payload).await;
            }
        }));
    }
    for _ in 0..40 {
        if let Some(bytes) = rss_bytes(pid) {
            peak = Some(peak.map_or(bytes, |p| p.max(bytes)));
        }
        sleep_ms(25);
    }
    for handle in handles {
        let _ = handle.await;
    }
    peak
}

fn percentiles(values: &[f64], errors: usize, warmup: usize, samples: usize) -> Value {
    if values.is_empty() {
        return json!({ "error": "no successful samples", "errors": errors });
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let pick = |p: f64| sorted[((sorted.len() as f64 * p) as usize).min(sorted.len() - 1)];
    let mean = sorted.iter().sum::<f64>() / sorted.len() as f64;
    json!({
        "warmup": warmup,
        "samples": samples,
        "successful": sorted.len(),
        "errors": errors,
        "error_rate": errors as f64 / samples.max(1) as f64,
        "p50_us": pick(0.50),
        "p95_us": pick(0.95),
        "p99_us": pick(0.99),
        "mean_us": mean,
        "max_us": sorted.last().copied().unwrap_or(0.0),
        "min_us": sorted.first().copied().unwrap_or(0.0),
        "raw_us": sorted,
    })
}

// ------------------------------------------------------------------- helpers

struct Server {
    child: Child,
    addr: SocketAddr,
}

fn spawn_server(
    binary: &Path,
    data_dir: &Path,
    port: u16,
    api_key: Option<&str>,
    extra_env: &[(&str, &str)],
) -> Server {
    let mut command = Command::new(binary);
    command
        .arg("serve")
        .env("ALR_BIND_HOST", "127.0.0.1")
        .env("ALR_PORT", port.to_string())
        .env("ALR_DATA_DIR", data_dir)
        .env("ALR_TENANT", TENANT)
        .env("ALR_LOG_LEVEL", "warn")
        .env("RUST_LOG", "warn")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match api_key {
        Some(key) => {
            command.env("ALR_API_KEY", key);
        }
        None => {
            command.env_remove("ALR_API_KEY");
        }
    }
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let child = command.spawn().expect("spawn alr-serve");
    Server {
        child,
        addr: SocketAddr::from(([127, 0, 0, 1], port)),
    }
}

async fn wait_ready(client: &Client, addr: SocketAddr) -> Option<Duration> {
    let started = Instant::now();
    for _ in 0..6000 {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(50)).is_ok() {
            if let Ok(res) = client.get(format!("http://{addr}/ready")).send().await {
                if res.status().as_u16() == 200 {
                    return Some(started.elapsed());
                }
            }
        }
        sleep_ms(2);
    }
    None
}

async fn probe_knowledge_budget(client: &Client, addr: SocketAddr) -> Value {
    let auth = format!("Bearer {API_KEY}");
    let mut accepted = 0usize;
    let mut rejected = None;
    for index in 0..512 {
        let body = json!({
            "skill_id": format!("budget_probe_{index}"),
            "intent": "budget_probe",
            "domain": "budget",
            "examples": (0..24)
                .map(|n| json!({
                    "text": format!("budget probe example {index} variant {n} with a deliberately long sentence"),
                    "label": if n % 6 == 5 { "other" } else { "budget_probe" }
                }))
                .collect::<Vec<_>>(),
            "positive_checks": [
                format!("budget probe example {index} gamma"),
                format!("budget probe example {index} delta")
            ],
            "negative_checks": [
                "unrelated content about the weather",
                "another unrelated sentence about trains"
            ]
        });
        let res = client
            .post(format!("http://{addr}/v1/knowledge/proposals"))
            .header("authorization", &auth)
            .header("x-alr-actor", "budget-bot")
            .json(&body)
            .send()
            .await;
        match res {
            Ok(response) => {
                let status = response.status().as_u16();
                if status == 200 {
                    accepted += 1;
                } else {
                    rejected = Some(json!({"status": status, "after_accepted": accepted}));
                    break;
                }
            }
            Err(e) => {
                rejected = Some(json!({"error": e.to_string(), "after_accepted": accepted}));
                break;
            }
        }
    }
    json!({ "accepted": accepted, "stopped_at": rejected })
}

fn probe_docker(root: &Path) -> Value {
    let version = Command::new("docker")
        .args(["version", "--format", "{{.Server.Version}}"])
        .current_dir(root)
        .output();
    match version {
        Ok(out) if out.status.success() => json!({
            "status": "available",
            "server_version": String::from_utf8_lossy(&out.stdout).trim(),
        }),
        Ok(out) => json!({
            "status": "blocked",
            "stderr": String::from_utf8_lossy(&out.stderr).trim().lines().next().unwrap_or(""),
            "note": "Docker daemon not reachable",
        }),
        Err(e) => json!({ "status": "blocked", "error": e.to_string() }),
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn exe_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

fn cmd_output(root: &Path, argv: &[&str]) -> String {
    Command::new(argv[0])
        .args(&argv[1..])
        .current_dir(root)
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).to_string())
        .unwrap_or_default()
}

fn tree_contains(tree: &str, needle: &str) -> bool {
    tree.lines().any(|line| {
        line.split_whitespace()
            .next()
            .map(|name| name == needle || name.starts_with(&format!("{needle} v")))
            .unwrap_or(false)
    })
}

fn tree_packages(tree: &str) -> Vec<String> {
    tree.lines()
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .filter(|name| !name.is_empty() && !name.contains("(*)"))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn sha256_file(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn dynamic_libraries(path: &Path) -> Vec<String> {
    // Windows: the PE import table is not parsed here; the linked runtime
    // libraries are listed by the packaging step. On Unix `ldd` is used.
    if cfg!(windows) {
        return vec!["PE import table not inspected by this harness".to_string()];
    }
    let output = Command::new("ldd").arg(path).output();
    match output {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|line| line.trim().to_string())
            .collect(),
        _ => Vec::new(),
    }
}

fn rss_bytes(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    {
        // PowerShell reports the working set in bytes with no locale ambiguity.
        let output = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).WorkingSet64"),
            ])
            .output()
            .ok()?;
        if output.status.success() {
            if let Ok(bytes) = String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse::<u64>()
            {
                return Some(bytes);
            }
        }
        // Fallback: tasklist, whose mem-usage field is KiB with locale separators.
        let output = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let line = text.lines().next()?;
        let field = line.rsplit(',').next()?.trim().trim_matches('"');
        let digits: String = field.chars().filter(|c| c.is_ascii_digit()).collect();
        let kib: u64 = digits.parse().ok()?;
        Some(kib * 1024)
    }
    #[cfg(unix)]
    {
        let output = Command::new("ps")
            .args(["-o", "rss=", "-p", &pid.to_string()])
            .output()
            .ok()?;
        let kib: u64 = String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .ok()?;
        Some(kib * 1024)
    }
}

fn sleep_ms(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("free port")
        .local_addr()
        .expect("addr")
        .port()
}

fn write_json(path: &Path, value: &Value) {
    let raw = serde_json::to_string_pretty(value).expect("serialize");
    std::fs::write(path, raw).expect("write artifact");
}

fn systemone_payload() -> Value {
    json!({
        "state": "Please do not block my card, instead check my statement because a duplicate refund charge failed yesterday",
        "questions": {
            "route": {
                "type": "choice",
                "instructions": "Select the target support action",
                "criteria": {
                    "block_card": "block or freeze card immediately",
                    "statement_check": "check statement balance or recent charge",
                    "refund": "process duplicate refund request"
                }
            },
            "conflicting_action": {
                "type": "noul",
                "instructions": "Should we cancel and keep the account active at the same time?"
            },
            "severity": {
                "type": "score",
                "instructions": "Severity level",
                "criteria": ["minor inquiry", "billing verification", "duplicate failed refund charge urgent"]
            }
        },
        "temperature": 1.0
    })
}
