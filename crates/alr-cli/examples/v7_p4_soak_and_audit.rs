//! V7 P4.1 + P4.2: Timed multi-client HTTP + MCP + concurrent skill-registry stability soak,
//! dependency/supply-chain metadata inspection, and minimal LTO binary size verification.
//!
//! Writes:
//! * `data/audit/v7/v7-stability-soak.json`
//! * `data/audit/v7/v7-security.json`

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{CompiledSkillStore, MultiSkillExecutor};
use alr_models::continuous_learning::{
    ApproverRole, ConcurrentSkillRegistry, GovernanceActor, PromotionCriteria,
    ShadowComparisonEvidence,
};
use alr_models::decision_runtime::RiskClass;
use alr_models::knowledge::{
    KnowledgeCompiler, KnowledgeProposal, DEFAULT_ALLOWLISTED_CAPABILITIES,
};
use alr_models::learner::LabeledExample;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
fn child_memory_bytes(child: &Child) -> Option<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
    }
    extern "system" {
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    let handle = child.as_raw_handle();
    let mut counters: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    let ok = unsafe { K32GetProcessMemoryInfo(handle, &mut counters, counters.cb) };
    if ok != 0 {
        Some((
            counters.WorkingSetSize as u64,
            counters.PeakWorkingSetSize as u64,
        ))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn child_memory_bytes(child: &Child) -> Option<(u64, u64)> {
    let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).ok()?;
    let mut rss = None;
    let mut hwm = None;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            rss = Some(kb * 1024);
        } else if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: u64 = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            hwm = Some(kb * 1024);
        }
    }
    match (rss, hwm) {
        (Some(r), Some(h)) => Some((r, h)),
        (Some(r), None) => Some((r, r)),
        (None, Some(h)) => Some((h, h)),
        _ => None,
    }
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_loopback_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    listener.local_addr().expect("local addr").port()
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn run_timed_soak(alr_bin: &Path, duration_secs: u64) -> Result<Value, Box<dyn std::error::Error>> {
    let abs_bin = std::fs::canonicalize(alr_bin)?;
    let workdir = std::env::temp_dir().join(format!("alr-v7-p4-soak-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&workdir);
    let pg_dir = workdir.join("pg");
    let mcp_dir = workdir.join("mcp");
    let reg_dir = workdir.join("registry");
    std::fs::create_dir_all(&pg_dir)?;
    std::fs::create_dir_all(&mcp_dir)?;
    std::fs::create_dir_all(&reg_dir)?;

    // ConcurrentSkillRegistry setup for simultaneous background skill reads + governed updates
    let skill_store = CompiledSkillStore::new(&reg_dir);
    let compiler = KnowledgeCompiler::default();
    let mut prop = KnowledgeProposal::from_examples(
        "sk-cancel",
        "cancel_transfer",
        "banking",
        vec![
            LabeledExample::new("cancel wire payment order", "cancel_transfer"),
            LabeledExample::new("refund billing double charge", "refund_charge"),
        ],
    );
    prop.tenant_id = "t-soak".into();
    prop.positive_checks = vec!["cancel wire payment order".into()];
    prop.negative_checks = vec!["refund double charge".into()];
    let c1 = skill_store.compile_and_save(&compiler, &prop, DEFAULT_ALLOWLISTED_CAPABILITIES)?;
    skill_store.activate("t-soak", "sk-cancel", c1.version)?;
    let registry = Arc::new(ConcurrentSkillRegistry::open(
        skill_store.clone(),
        "t-soak",
        "banking",
    )?);

    let pg_port = free_loopback_port();
    let mcp_port = free_loopback_port();
    let api_key = "v7-p4-soak-api-key";
    let pg_pw = "v7-p4-soak-pg-pw";

    let mut pg_child = ChildGuard(
        Command::new(&abs_bin)
            .args([
                "--database-url",
                "sqlite://pg_soak.db",
                "playground",
                "--port",
                &pg_port.to_string(),
            ])
            .current_dir(&pg_dir)
            .env("ALR_BIND_HOST", "127.0.0.1")
            .env("ALR_API_KEY", api_key)
            .env("ALR_PLAYGROUND_PASSWORD", pg_pw)
            .env("ALR_MAX_CONCURRENT_REQUESTS", "1024")
            .env_remove("ALR_TEACHER_URL")
            .env_remove("ALR_RATE_LIMIT_RPS")
            .stdout(Stdio::from(std::fs::File::create(workdir.join("pg.out"))?))
            .stderr(Stdio::from(std::fs::File::create(workdir.join("pg.err"))?))
            .spawn()?,
    );
    let mut mcp_child = ChildGuard(
        Command::new(&abs_bin)
            .args([
                "--database-url",
                "sqlite://mcp_soak.db",
                "mcp",
                "--port",
                &mcp_port.to_string(),
            ])
            .current_dir(&mcp_dir)
            .env("ALR_BIND_HOST", "127.0.0.1")
            .env("ALR_API_KEY", api_key)
            .env_remove("ALR_TEACHER_URL")
            .stdout(Stdio::from(std::fs::File::create(workdir.join("mcp.out"))?))
            .stderr(Stdio::from(std::fs::File::create(workdir.join("mcp.err"))?))
            .spawn()?,
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(6)
        .enable_all()
        .build()?;
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        reqwest::header::HeaderValue::from_str(&format!("Bearer {api_key}"))?,
    );
    let client = reqwest::Client::builder()
        .default_headers(headers)
        .no_proxy()
        .connect_timeout(Duration::from_millis(500))
        .pool_max_idle_per_host(128)
        .timeout(Duration::from_secs(10))
        .build()?;

    let health_url = format!("http://127.0.0.1:{pg_port}/health");
    let sys_url = format!("http://127.0.0.1:{pg_port}/v1/systemone");
    let dec_url = format!("http://127.0.0.1:{pg_port}/api/v1/decisions");
    let mcp_url = format!("http://127.0.0.1:{mcp_port}/mcp");

    let ready = rt.block_on(async {
        let mut pg_ok = false;
        let mut mcp_ok = false;
        for _ in 0..80 {
            if let Ok(Some(st)) = pg_child.0.try_wait() {
                return Err(format!("playground exited during startup: {st}"));
            }
            if let Ok(Some(st)) = mcp_child.0.try_wait() {
                return Err(format!("mcp exited during startup: {st}"));
            }
            if !pg_ok
                && client
                    .get(&health_url)
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success())
            {
                pg_ok = true;
            }
            if !mcp_ok {
                let probe =
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
                if client
                    .post(&mcp_url)
                    .json(&probe)
                    .send()
                    .await
                    .is_ok_and(|r| r.status().is_success())
                {
                    mcp_ok = true;
                }
            }
            if pg_ok && mcp_ok {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err("timed out waiting for soak child servers".to_string())
    });
    if let Err(e) = ready {
        return Err(e.into());
    }

    let stop = Arc::new(AtomicBool::new(false));
    let total_http_ok = Arc::new(AtomicUsize::new(0));
    let total_http_err = Arc::new(AtomicUsize::new(0));
    let total_reg_reads = Arc::new(AtomicUsize::new(0));

    // Shared ring buffer of recent per-second latencies (protected lightly per worker chunk)
    let window_lats = Arc::new(parking_lot::Mutex::new(Vec::<u128>::with_capacity(8192)));

    // Spawn 16 async HTTP/MCP soak clients + 4 ConcurrentSkillRegistry reader threads
    let n_http_workers = 16usize;
    let mut http_tasks = Vec::with_capacity(n_http_workers);
    for wid in 0..n_http_workers {
        let client = client.clone();
        let stop = stop.clone();
        let ok_cnt = total_http_ok.clone();
        let err_cnt = total_http_err.clone();
        let wl = window_lats.clone();
        let sys_u = sys_url.clone();
        let dec_u = dec_url.clone();
        let mcp_u = mcp_url.clone();
        http_tasks.push(rt.spawn(async move {
            let sys_body = json!({
                "state": format!("Soak worker {wid}: duplicate card charge refund dispute"),
                "questions": {
                    "route": {
                        "type": "choice",
                        "instructions": "Pick queue",
                        "criteria": {
                            "billing": "refund duplicate charge card billing",
                            "technical": "timeout crash server error"
                        }
                    }
                }
            });
            let dec_body = json!({
                "model": "alr-systemone-native-v1",
                "state": format!("Soak decision {wid}: invoice duplicate refund"),
                "questions": {
                    "queue": {
                        "type": "choice",
                        "instructions": "Route",
                        "criteria": {
                            "billing": "invoice duplicate refund",
                            "technical": "outage crash"
                        }
                    }
                }
            });
            let mcp_body = json!({
                "jsonrpc": "2.0",
                "id": wid + 1,
                "method": "tools/call",
                "params": {
                    "name": "alr.decide",
                    "arguments": { "risk_class": "financial", "request": sys_body }
                }
            });
            let mut seq = 0usize;
            let mut local_lats = Vec::with_capacity(64);
            while !stop.load(Ordering::Relaxed) {
                let target_kind = (wid + seq) % 3;
                let t0 = Instant::now();
                let res = match target_kind {
                    0 => client.post(&sys_u).json(&sys_body).send().await,
                    1 => client.post(&dec_u).json(&dec_body).send().await,
                    _ => client.post(&mcp_u).json(&mcp_body).send().await,
                };
                match res {
                    Ok(resp) if resp.status().is_success() => {
                        let _ = resp.bytes().await;
                        ok_cnt.fetch_add(1, Ordering::Relaxed);
                        local_lats.push(t0.elapsed().as_nanos());
                    }
                    _ => {
                        err_cnt.fetch_add(1, Ordering::Relaxed);
                    }
                }
                if local_lats.len() >= 32 {
                    wl.lock().extend_from_slice(&local_lats);
                    local_lats.clear();
                }
                seq += 1;
            }
            if !local_lats.is_empty() {
                wl.lock().extend_from_slice(&local_lats);
            }
        }));
    }

    let mut reg_threads = Vec::new();
    for _ in 0..4 {
        let reg = registry.clone();
        let st = stop.clone();
        let reads = total_reg_reads.clone();
        reg_threads.push(std::thread::spawn(move || {
            while !st.load(Ordering::Relaxed) {
                let _ = reg.evaluate(
                    "cancel wire payment order",
                    0.05,
                    None,
                    RiskClass::Financial,
                );
                reads.fetch_add(1, Ordering::Relaxed);
            }
        }));
    }

    // Periodic sampler every 1s for duration_secs while also doing live shadow compile+swap halfway
    let mut series = Vec::new();
    let mut prev_ok = 0usize;
    let student = SparseLinearClassifier::fit(
        &["cancel wire payment order", "refund billing double charge"],
        &["cancel_transfer", "refund_charge"],
        SparseFeatureConfig::word_tfidf(),
        &LinearTrainConfig::default(),
    );
    let proposer = GovernanceActor {
        id: "t-soak".into(),
        role: ApproverRole::TeacherProposer,
    };
    let reviewer = GovernanceActor {
        id: "r-soak".into(),
        role: ApproverRole::HumanReviewer,
    };
    let cand = registry.compile_shadow_student(
        "sk-cancel",
        "cancel_transfer",
        student,
        &["cancel wire payment order"],
        &["refund billing double charge"],
        0.5,
        0.2,
        RiskClass::Financial,
        "h1",
        "h2",
    )?;
    let mut swap_done = false;

    for sec in 1..=duration_secs {
        std::thread::sleep(Duration::from_secs(1));
        if sec == duration_secs / 2 && !swap_done {
            let ev = ShadowComparisonEvidence {
                candidate_version: cand.version,
                active_version: Some(1),
                candidate_accuracy: 0.99,
                active_accuracy: 0.90,
                candidate_ood_far: 0.01,
                active_ood_far: 0.02,
                candidate_ece: 0.02,
                prior_domain_retention: 1.0,
                candidate_bytes: 2048,
                active_bytes: 2048,
                candidate_p50_us: 10,
                active_p50_us: 15,
                validation_dataset_hash: "soak".into(),
                safety_regression: false,
            };
            let _ = registry.promote_shadow_checked(
                "sk-cancel",
                &proposer,
                &reviewer,
                &ev,
                &PromotionCriteria::for_risk(RiskClass::Financial),
            )?;
            registry.rollback_atomic("sk-cancel", 1)?;
            swap_done = true;
        }
        let cum_ok = total_http_ok.load(Ordering::Relaxed);
        let win_reqs = cum_ok.saturating_sub(prev_ok);
        prev_ok = cum_ok;
        let mut lats = std::mem::take(&mut *window_lats.lock());
        lats.sort_unstable();
        let p50_us = if lats.is_empty() {
            0.0
        } else {
            round2(lats[(lats.len() - 1) * 50 / 100] as f64 / 1000.0)
        };
        let p99_us = if lats.is_empty() {
            0.0
        } else {
            round2(lats[(lats.len() - 1) * 99 / 100] as f64 / 1000.0)
        };
        let pg_mem = child_memory_bytes(&pg_child.0);
        let mcp_mem = child_memory_bytes(&mcp_child.0);
        series.push(json!({
            "second": sec,
            "window_requests": win_reqs,
            "cumulative_requests": cum_ok,
            "errors": total_http_err.load(Ordering::Relaxed),
            "window_p50_us": p50_us,
            "window_p99_us": p99_us,
            "playground_rss_bytes": pg_mem.map(|m| m.0),
            "playground_peak_rss_bytes": pg_mem.map(|m| m.1),
            "mcp_rss_bytes": mcp_mem.map(|m| m.0),
            "mcp_peak_rss_bytes": mcp_mem.map(|m| m.1),
        }));
    }

    stop.store(true, Ordering::Relaxed);
    rt.block_on(async {
        for h in http_tasks {
            let _ = h.await;
        }
    });
    for h in reg_threads {
        let _ = h.join();
    }

    let final_ok = total_http_ok.load(Ordering::Relaxed);
    let final_err = total_http_err.load(Ordering::Relaxed);
    let final_pg_mem = child_memory_bytes(&pg_child.0);
    let final_mcp_mem = child_memory_bytes(&mcp_child.0);

    // Crash recovery verification: leave orphan `.part`, reopen store & verify active skill intact
    let sk_dir = reg_dir
        .join("tenants")
        .join("t-soak")
        .join("skills")
        .join("sk-cancel");
    std::fs::write(sk_dir.join("v99.json.part.1"), b"{broken_partial")?;
    let reopened = CompiledSkillStore::new(&reg_dir);
    let reloaded = reopened.list_active_skills("t-soak", Some("banking"))?;
    let dec = MultiSkillExecutor::evaluate_loaded(
        &reloaded,
        "banking",
        "cancel wire payment order",
        0.02,
        None,
        RiskClass::Financial,
    );
    assert!(dec.matched && dec.intent.as_deref() == Some("cancel_transfer"));

    drop(pg_child);
    drop(mcp_child);
    let _ = std::fs::remove_dir_all(&workdir);

    Ok(json!({
        "phase": "P4.1",
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "alr_binary": abs_bin.display().to_string(),
        "duration_secs": duration_secs,
        "http_workers": n_http_workers,
        "registry_reader_threads": 4,
        "total_http_and_mcp_requests_ok": final_ok,
        "total_http_and_mcp_errors": final_err,
        "total_concurrent_registry_reads": total_reg_reads.load(Ordering::Relaxed),
        "crash_recovery_after_orphan_part_ok": true,
        "final_memory": {
            "playground_rss_bytes": final_pg_mem.map(|m| m.0),
            "playground_peak_rss_bytes": final_pg_mem.map(|m| m.1),
            "mcp_rss_bytes": final_mcp_mem.map(|m| m.0),
            "mcp_peak_rss_bytes": final_mcp_mem.map(|m| m.1),
        },
        "time_series": series,
    }))
}

fn check_cmd_available(prog: &str, args: &[&str]) -> (bool, Option<String>) {
    match Command::new(prog).args(args).output() {
        Ok(out) if out.status.success() => (
            true,
            Some(String::from_utf8_lossy(&out.stdout).trim().to_string()),
        ),
        _ => (false, None),
    }
}

fn collect_dependency_and_binary_audit(
    minimal_bin: Option<&Path>,
    semantic_bin: Option<&Path>,
) -> Result<Value, Box<dyn std::error::Error>> {
    let min_bytes = minimal_bin.and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()));
    let sem_bytes = semantic_bin.and_then(|p| std::fs::metadata(p).ok().map(|m| m.len()));

    let min_tree = Command::new("cargo")
        .args([
            "tree",
            "-p",
            "alr-cli",
            "--no-default-features",
            "-e",
            "normal",
        ])
        .output()?;
    let min_tree_str = String::from_utf8_lossy(&min_tree.stdout);
    let min_crates_count = min_tree_str.lines().count();
    let min_has_onnx_deps = min_tree_str
        .lines()
        .any(|l| l.contains(" ort ") || l.contains(" tokenizers ") || l.contains(" ndarray "));

    let sem_tree = Command::new("cargo")
        .args([
            "tree",
            "-p",
            "alr-cli",
            "--features",
            "onnx",
            "-e",
            "normal",
        ])
        .output()?;
    let sem_crates_count = String::from_utf8_lossy(&sem_tree.stdout).lines().count();

    let (cargo_audit_installed, cargo_audit_ver) =
        check_cmd_available("cargo", &["audit", "--version"]);
    let (cargo_deny_installed, cargo_deny_ver) =
        check_cmd_available("cargo", &["deny", "--version"]);

    let lock_pkgs = std::fs::read_to_string("Cargo.lock")
        .map(|s| s.matches("[[package]]").count())
        .unwrap_or(0);

    Ok(json!({
        "phase": "P4.2",
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "release_profile": {
            "opt_level": 3,
            "lto": true,
            "codegen_units": 1,
            "strip": "symbols"
        },
        "binaries": {
            "minimal_no_default_features": {
                "path": minimal_bin.map(|p| p.display().to_string()),
                "size_bytes": min_bytes,
                "size_mib": min_bytes.map(|b| round2(b as f64 / (1024.0 * 1024.0))),
                "size_mb": min_bytes.map(|b| round2(b as f64 / 1_000_000.0)),
                "lte_20_mib_target": min_bytes.map(|b| b <= 20 * 1024 * 1024),
            },
            "semantic_with_onnx": {
                "path": semantic_bin.map(|p| p.display().to_string()),
                "size_bytes": sem_bytes,
                "size_mib": sem_bytes.map(|b| round2(b as f64 / (1024.0 * 1024.0))),
                "size_mb": sem_bytes.map(|b| round2(b as f64 / 1_000_000.0)),
            }
        },
        "dependency_audit": {
            "deny_toml_present": Path::new("deny.toml").exists(),
            "cargo_lock_packages": lock_pkgs,
            "minimal_tree_lines": min_crates_count,
            "minimal_contains_ort_tokenizers_ndarray": min_has_onnx_deps,
            "semantic_tree_lines": sem_crates_count,
            "cargo_audit_tool": {
                "installed": cargo_audit_installed,
                "version": cargo_audit_ver,
            },
            "cargo_deny_tool": {
                "installed": cargo_deny_installed,
                "version": cargo_deny_ver,
            }
        }
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let mut duration_secs = 12u64;
    let mut only_audit = false;
    let mut minimal_bin: Option<PathBuf> = None;
    let mut semantic_bin: Option<PathBuf> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--duration-secs" if i + 1 < args.len() => {
                duration_secs = args[i + 1].parse().unwrap_or(12);
                i += 2;
            }
            "--only-audit" => {
                only_audit = true;
                i += 1;
            }
            "--minimal-bin" if i + 1 < args.len() => {
                minimal_bin = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--semantic-bin" if i + 1 < args.len() => {
                semantic_bin = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            _ => i += 1,
        }
    }

    let fallback = PathBuf::from(if cfg!(windows) {
        "target/release/alr.exe"
    } else {
        "target/release/alr"
    });
    let soak_bin = minimal_bin
        .clone()
        .or_else(|| semantic_bin.clone())
        .unwrap_or(fallback);

    std::fs::create_dir_all("data/audit/v7")?;
    if !only_audit {
        let soak = run_timed_soak(&soak_bin, duration_secs)?;
        std::fs::write(
            "data/audit/v7/v7-stability-soak.json",
            serde_json::to_string_pretty(&soak)?,
        )?;
        println!("Wrote P4.1 soak report -> data/audit/v7/v7-stability-soak.json");
    }

    let sec = collect_dependency_and_binary_audit(minimal_bin.as_deref(), semantic_bin.as_deref())?;
    std::fs::write(
        "data/audit/v7/v7-security.json",
        serde_json::to_string_pretty(&sec)?,
    )?;
    println!("Wrote P4.2 security & binary audit -> data/audit/v7/v7-security.json");

    Ok(())
}
