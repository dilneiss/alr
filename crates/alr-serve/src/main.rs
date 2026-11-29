//! `alr-serve` — the headless ALR runtime.
//!
//! One canonical intelligence engine, two transports (REST and MCP), no
//! application dependencies. Configuration is entirely environment-driven and
//! validated before the port is opened.
//!
//! ```text
//! alr-serve serve    # run until SIGINT/SIGTERM
//! alr-serve doctor   # diagnose configuration, storage, calibration, port
//! ```

use alr_serving::{server::AppState, ServeConfig};
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use std::net::TcpListener as StdTcpListener;

#[derive(Parser)]
#[command(
    name = "alr-serve",
    version,
    about = "Headless Autonomous Learning Runtime: learn once, decide locally.",
    long_about = "Canonical Choice/Noul/Score decisions, governed knowledge lifecycle and \
                  incremental knowledge updates over REST and MCP. No browser automation, \
                  games, trading, perception or ONNX runtime is required unless you build the \
                  `semantic` feature."
)]
struct Cli {
    /// Override ALR_BIND_HOST.
    #[arg(long, global = true)]
    bind: Option<String>,

    /// Override ALR_PORT.
    #[arg(long, global = true)]
    port: Option<u16>,

    /// Override ALR_DATA_DIR.
    #[arg(long, global = true)]
    data_dir: Option<String>,

    /// Emit machine-readable JSON (doctor, serve startup line).
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the headless runtime until SIGINT/SIGTERM.
    Serve,
    /// Diagnose configuration, credentials, storage, calibration and the port.
    Doctor {
        /// Inspect writer locks and persisted metadata without mutating files.
        #[arg(long)]
        read_only: bool,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = build_config(&cli)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("cannot build the tokio runtime")?;

    match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => runtime.block_on(alr_serving::run(config)),
        Command::Doctor { read_only } => {
            let report = runtime.block_on(doctor(&config, read_only));
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print_human(&report);
            }
            let failed = report["checks"]
                .as_array()
                .map(|checks| checks.iter().any(|c| c["status"].as_str() == Some("fail")))
                .unwrap_or(true);
            if failed {
                std::process::exit(1);
            }
            Ok(())
        }
    }
}

fn build_config(cli: &Cli) -> Result<ServeConfig> {
    // Command-line overrides are applied through the same validated parser: a
    // bad `--port` cannot bypass validation.
    let bind = cli.bind.clone();
    let port = cli.port.map(|p| p.to_string());
    let data_dir = cli.data_dir.clone();
    let config = ServeConfig::from_lookup(|key| match key {
        "ALR_BIND_HOST" => bind.clone().or_else(|| std::env::var(key).ok()),
        "ALR_PORT" => port.clone().or_else(|| std::env::var(key).ok()),
        "ALR_DATA_DIR" => data_dir.clone().or_else(|| std::env::var(key).ok()),
        other => std::env::var(other).ok(),
    })
    .map_err(|e| anyhow::anyhow!("configuration error: {e}"))?;
    config
        .validate()
        .map_err(|e| anyhow::anyhow!("configuration error: {e}"))?;
    Ok(config)
}

async fn doctor(config: &ServeConfig, read_only: bool) -> Value {
    let mut checks: Vec<Value> = Vec::new();

    checks.push(check(
        "configuration",
        "pass",
        if read_only {
            "environment parsed and validated (read-only mode)"
        } else {
            "environment parsed and validated"
        },
    ));
    checks.push(check(
        "credentials",
        if config.requires_auth() {
            "pass"
        } else {
            "warn"
        },
        if config.requires_auth() {
            "ALR_API_KEY configured (value redacted)"
        } else {
            "no ALR_API_KEY: loopback-only, knowledge management disabled"
        },
    ));

    let lock_inspections = AppState::inspect_locks_read_only(config);
    let any_active_writer = lock_inspections
        .as_ref()
        .map(|items| {
            items.iter().any(|(_, info)| {
                matches!(
                    info.status,
                    alr_serving::DirectoryLockStatus::LockedByActiveWriter
                        | alr_serving::DirectoryLockStatus::LockedInCurrentProcess
                )
            })
        })
        .unwrap_or(false);

    match &lock_inspections {
        Ok(items) => {
            let summary = items
                .iter()
                .map(|(role, info)| {
                    let owner = info
                        .active_owner
                        .as_ref()
                        .map(|o| format!(" pid={}", o.pid))
                        .unwrap_or_default();
                    format!("{role}={:?}({}{owner})", info.status, info.canonical_dir)
                })
                .collect::<Vec<_>>()
                .join("; ");
            checks.push(check(
                "writer_locks",
                if !read_only && any_active_writer {
                    "fail"
                } else {
                    "pass"
                },
                summary,
            ));
        }
        Err(error) => {
            checks.push(check(
                "writer_locks",
                "fail",
                format!("lock inspection failed: {error}"),
            ));
        }
    }

    if read_only {
        let dir_exists = config.data_dir.is_dir();
        checks.push(check(
            "storage",
            if dir_exists { "pass" } else { "warn" },
            if dir_exists {
                format!(
                    "{} exists (read-only inspection; no probe written)",
                    config.data_dir.display()
                )
            } else {
                format!("{} does not exist yet", config.data_dir.display())
            },
        ));
    } else if any_active_writer {
        checks.push(check(
            "storage",
            "fail",
            format!(
                "{} is locked by another writer; skipping write probe cleanly",
                config.data_dir.display()
            ),
        ));
    } else {
        let data_dir_ok = {
            let probe = config.data_dir.join(".alr-serve-doctor");
            let created = std::fs::create_dir_all(&config.data_dir)
                .and_then(|_| std::fs::write(&probe, b"ok"))
                .and_then(|_| std::fs::remove_file(&probe));
            created.is_ok()
        };
        checks.push(check(
            "storage",
            if data_dir_ok { "pass" } else { "fail" },
            if data_dir_ok {
                format!("{} is writable", config.data_dir.display())
            } else {
                format!("{} is not writable", config.data_dir.display())
            },
        ));
    }

    let decision = alr_serving::DecisionRuntime::new(config);
    checks.push(match &decision {
        Ok(rt) => check(
            "calibration",
            "pass",
            format!(
                "status={} engine={} dir={}",
                rt.calibration_status().as_str(),
                rt.engine_version(),
                rt.calibration_dir()
                    .map(|d| d.display().to_string())
                    .unwrap_or_else(|| "none".to_string())
            ),
        ),
        Err(e) => check("calibration", "fail", e.clone()),
    });

    if read_only {
        let reg_path = config.artifact_root().join("registry.json");
        let reg_summary = if reg_path.exists() {
            match std::fs::read(&reg_path)
                .ok()
                .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
            {
                Some(reg) => {
                    let active = reg["active"].as_str().unwrap_or("none");
                    let gen = reg["generation"].as_u64().unwrap_or(0);
                    let records = reg["records"].as_array().map(|r| r.len()).unwrap_or(0);
                    check(
                        "knowledge",
                        "pass",
                        format!(
                            "read-only artifact registry: active={active} generation={gen} records={records}"
                        ),
                    )
                }
                None => check(
                    "knowledge",
                    "fail",
                    format!("unreadable registry {}", reg_path.display()),
                ),
            }
        } else {
            check(
                "knowledge",
                "pass",
                "read-only mode: no artifact registry persisted yet",
            )
        };
        checks.push(reg_summary);
    } else {
        let state = AppState::new(config.clone());
        let knowledge = match &state {
            Ok(state) => {
                let status = state.knowledge.status(None);
                match status {
                    Ok(status) => {
                        let skills = status["domains"]
                            .as_array()
                            .map(|domains| {
                                domains
                                    .iter()
                                    .map(|d| d["active_skills"].as_u64().unwrap_or(0))
                                    .sum::<u64>()
                            })
                            .unwrap_or(0);
                        check(
                            "knowledge",
                            "pass",
                            format!(
                                "{skills} active skill(s) under {}",
                                config.data_dir.display()
                            ),
                        )
                    }
                    Err(e) => check("knowledge", "fail", e.to_string()),
                }
            }
            Err(e) => check("knowledge", "fail", e.to_string()),
        };
        checks.push(knowledge);
    }

    let port_free = StdTcpListener::bind(config.bind_addr()).is_ok();
    checks.push(check(
        "port",
        if port_free {
            "pass"
        } else if read_only {
            "warn"
        } else {
            "fail"
        },
        if port_free {
            format!("{} is available", config.bind_addr())
        } else {
            format!("{} is already in use", config.bind_addr())
        },
    ));

    #[cfg(feature = "semantic")]
    {
        let store = alr_semantic::ModelStore::from_env();
        match store.list() {
            Ok(models) if !models.is_empty() => checks.push(check(
                "semantic",
                "pass",
                format!("{} local model(s) installed", models.len()),
            )),
            Ok(_) => checks.push(check(
                "semantic",
                "warn",
                "no local semantic models installed; decisions remain local and lexical",
            )),
            Err(e) => checks.push(check("semantic", "warn", e.to_string())),
        }
    }
    #[cfg(not(feature = "semantic"))]
    {
        checks.push(check(
            "semantic",
            "warn",
            "minimal build: ONNX encoder and tokenizers are not linked",
        ));
    }

    json!({
        "service": alr_serving::SERVICE_NAME,
        "version": alr_serving::SERVE_VERSION,
        "profile": if cfg!(feature = "semantic") { "headless-semantic" } else { "headless-minimal" },
        "config": config.redacted_summary(),
        "checks": checks,
    })
}

fn check(name: &str, status: &str, detail: impl Into<String>) -> Value {
    json!({ "check": name, "status": status, "detail": detail.into() })
}

fn print_human(report: &Value) {
    println!(
        "{} {} ({})",
        report["service"].as_str().unwrap_or("alr-serve"),
        report["version"].as_str().unwrap_or("?"),
        report["profile"].as_str().unwrap_or("?")
    );
    if let Some(checks) = report["checks"].as_array() {
        for entry in checks {
            let status = entry["status"].as_str().unwrap_or("?");
            let marker = match status {
                "pass" => "ok  ",
                "warn" => "warn",
                _ => "FAIL",
            };
            println!(
                "  [{marker}] {:<14} {}",
                entry["check"].as_str().unwrap_or("?"),
                entry["detail"].as_str().unwrap_or("")
            );
        }
    }
}
