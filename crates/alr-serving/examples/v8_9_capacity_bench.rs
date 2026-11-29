//! V8.9 Track E: Compiled Rust HTTP Capacity & Saturation Load Generator.
//!
//! Uses Tokio TCP keep-alive connections directly against a running `alr-serve` instance
//! to push beyond client-side interpreter limits (Python GIL ceiling ~6k RPS) through
//! real server saturation / backpressure (HTTP 503 / 429 / timeouts) and verify clean
//! post-overload recovery.

use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[derive(Clone)]
struct RunConfig {
    addr: String,
    path: String,
    api_key: String,
    payload: Vec<u8>,
    request_timeout_ms: u64,
}

async fn send_keepalive_request(
    stream: &mut Option<BufReader<TcpStream>>,
    cfg: &RunConfig,
) -> std::result::Result<(u16, u64), &'static str> {
    let t0 = Instant::now();
    if stream.is_none() {
        let tcp = match tokio::time::timeout(
            Duration::from_millis(cfg.request_timeout_ms),
            TcpStream::connect(&cfg.addr),
        )
        .await
        {
            Ok(Ok(s)) => s,
            Ok(Err(_)) => return Err("connect_err"),
            Err(_) => return Err("connect_timeout"),
        };
        let _ = tcp.set_nodelay(true);
        *stream = Some(BufReader::new(tcp));
    }

    let reader = stream.as_mut().unwrap();
    let header = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
        cfg.path,
        cfg.addr,
        cfg.api_key,
        cfg.payload.len()
    );

    let io_res = tokio::time::timeout(Duration::from_millis(cfg.request_timeout_ms), async {
        let inner = reader.get_mut();
        inner
            .write_all(header.as_bytes())
            .await
            .map_err(|_| "write_err")?;
        inner
            .write_all(&cfg.payload)
            .await
            .map_err(|_| "write_err")?;

        let mut status_line = String::new();
        let n = reader
            .read_line(&mut status_line)
            .await
            .map_err(|_| "read_err")?;
        if n == 0 {
            return Err("eof");
        }
        let code: u16 = status_line
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or("bad_status")?;

        let mut content_length: usize = 0;
        let mut close_conn = false;
        loop {
            let mut line = String::new();
            let h = reader.read_line(&mut line).await.map_err(|_| "hdr_err")?;
            if h == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(rest) = lower.strip_prefix("content-length:") {
                content_length = rest.trim().parse().unwrap_or(0);
            } else if let Some(rest) = lower.strip_prefix("connection:") {
                if rest.contains("close") {
                    close_conn = true;
                }
            }
        }
        if content_length > 0 {
            let mut discard = vec![0u8; content_length];
            tokio::io::AsyncReadExt::read_exact(reader, &mut discard)
                .await
                .map_err(|_| "body_err")?;
        }
        Ok((code, close_conn))
    })
    .await;

    match io_res {
        Ok(Ok((code, close_conn))) => {
            if close_conn {
                *stream = None;
            }
            Ok((code, t0.elapsed().as_micros() as u64))
        }
        Ok(Err(reason)) => {
            *stream = None;
            Err(reason)
        }
        Err(_) => {
            *stream = None;
            Err("request_timeout")
        }
    }
}

async fn run_closed_loop_level(
    cfg: RunConfig,
    concurrency: usize,
    duration_secs: u64,
) -> serde_json::Value {
    let stop = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::with_capacity(concurrency);
    let t_start = Instant::now();

    for _ in 0..concurrency {
        let c = cfg.clone();
        let s = stop.clone();
        handles.push(tokio::spawn(async move {
            let mut stream = None;
            let mut lats = Vec::with_capacity(4096);
            let mut ok_200 = 0u64;
            let mut status_counts: BTreeMap<u16, u64> = BTreeMap::new();
            let mut net_errs: BTreeMap<&'static str, u64> = BTreeMap::new();
            while !s.load(Ordering::Relaxed) {
                match send_keepalive_request(&mut stream, &c).await {
                    Ok((code, us)) => {
                        *status_counts.entry(code).or_default() += 1;
                        if code == 200 {
                            ok_200 += 1;
                            lats.push(us);
                        }
                    }
                    Err(reason) => {
                        *net_errs.entry(reason).or_default() += 1;
                    }
                }
            }
            (lats, ok_200, status_counts, net_errs)
        }));
    }

    tokio::time::sleep(Duration::from_secs(duration_secs)).await;
    stop.store(true, Ordering::Relaxed);

    let mut all_lats = Vec::new();
    let mut total_200 = 0u64;
    let mut total_by_status: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_errs: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_completed = 0u64;

    for h in handles {
        if let Ok((lats, ok_200, sc, errs)) = h.await {
            all_lats.extend(lats);
            total_200 += ok_200;
            for (k, v) in sc {
                total_completed += v;
                *total_by_status.entry(k.to_string()).or_default() += v;
            }
            for (k, v) in errs {
                *total_errs.entry(k.to_string()).or_default() += v;
            }
        }
    }

    let elapsed = t_start.elapsed().as_secs_f64();
    summarize_point(
        "closed_loop",
        json!({"concurrency": concurrency, "duration_s": duration_secs}),
        elapsed,
        total_completed,
        total_200,
        all_lats,
        total_by_status,
        total_errs,
    )
}

async fn run_open_loop_rate(
    cfg: RunConfig,
    target_rps: u64,
    duration_secs: u64,
    workers: usize,
) -> serde_json::Value {
    let stop = Arc::new(AtomicBool::new(false));
    let scheduled = Arc::new(AtomicU64::new(0));
    let completed = Arc::new(AtomicU64::new(0));
    let t_start = Instant::now();
    let mut handles = Vec::with_capacity(workers);
    let interval_ns = (1_000_000_000.0 / target_rps.max(1) as f64) * workers as f64;

    for wid in 0..workers {
        let c = cfg.clone();
        let s = stop.clone();
        let sched = scheduled.clone();
        let comp = completed.clone();
        handles.push(tokio::spawn(async move {
            let mut stream = None;
            let mut lats = Vec::with_capacity(4096);
            let mut ok_200 = 0u64;
            let mut status_counts: BTreeMap<u16, u64> = BTreeMap::new();
            let mut net_errs: BTreeMap<&'static str, u64> = BTreeMap::new();
            let mut step = 0u64;
            let base = t_start
                + Duration::from_nanos(((wid as f64 / workers as f64) * interval_ns) as u64);
            while !s.load(Ordering::Relaxed) {
                let due = base + Duration::from_nanos((step as f64 * interval_ns) as u64);
                let now = Instant::now();
                if due > now {
                    tokio::time::sleep_until(due.into()).await;
                }
                if s.load(Ordering::Relaxed) {
                    break;
                }
                step += 1;
                sched.fetch_add(1, Ordering::Relaxed);
                match send_keepalive_request(&mut stream, &c).await {
                    Ok((code, us)) => {
                        comp.fetch_add(1, Ordering::Relaxed);
                        *status_counts.entry(code).or_default() += 1;
                        if code == 200 {
                            ok_200 += 1;
                            lats.push(us);
                        }
                    }
                    Err(reason) => {
                        *net_errs.entry(reason).or_default() += 1;
                    }
                }
            }
            (lats, ok_200, status_counts, net_errs)
        }));
    }

    tokio::time::sleep(Duration::from_secs(duration_secs)).await;
    stop.store(true, Ordering::Relaxed);

    let mut all_lats = Vec::new();
    let mut total_200 = 0u64;
    let mut total_by_status: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_errs: BTreeMap<String, u64> = BTreeMap::new();

    for h in handles {
        if let Ok((lats, ok_200, sc, errs)) = h.await {
            all_lats.extend(lats);
            total_200 += ok_200;
            for (k, v) in sc {
                *total_by_status.entry(k.to_string()).or_default() += v;
            }
            for (k, v) in errs {
                *total_errs.entry(k.to_string()).or_default() += v;
            }
        }
    }

    let elapsed = t_start.elapsed().as_secs_f64();
    let sched_n = scheduled.load(Ordering::Relaxed);
    let comp_n = completed.load(Ordering::Relaxed);
    summarize_point(
        "open_loop",
        json!({
            "target_rps": target_rps,
            "workers": workers,
            "scheduled": sched_n,
            "completed": comp_n,
            "completion_ratio": if sched_n > 0 { comp_n as f64 / sched_n as f64 } else { 1.0 },
        }),
        elapsed,
        comp_n,
        total_200,
        all_lats,
        total_by_status,
        total_errs,
    )
}

#[allow(clippy::too_many_arguments)]
fn summarize_point(
    mode: &str,
    params: serde_json::Value,
    elapsed_s: f64,
    total_completed: u64,
    ok_200: u64,
    mut lats_us: Vec<u64>,
    status_counts: BTreeMap<String, u64>,
    errors: BTreeMap<String, u64>,
) -> serde_json::Value {
    lats_us.sort_unstable();
    let pct = |q: f64| -> Option<f64> {
        if lats_us.is_empty() {
            return None;
        }
        let idx = (((lats_us.len() - 1) as f64) * q).round() as usize;
        Some(lats_us[idx] as f64 / 1000.0)
    };
    json!({
        "mode": mode,
        "params": params,
        "elapsed_s": (elapsed_s * 1000.0).round() / 1000.0,
        "total_completed": total_completed,
        "ok_200": ok_200,
        "achieved_rps_all": (total_completed as f64 / elapsed_s * 10.0).round() / 10.0,
        "achieved_rps_200": (ok_200 as f64 / elapsed_s * 10.0).round() / 10.0,
        "status_counts": status_counts,
        "network_errors": errors,
        "latency_ms": {
            "p50": pct(0.50),
            "p95": pct(0.95),
            "p99": pct(0.99),
            "max": lats_us.last().map(|&v| v as f64 / 1000.0),
        }
    })
}

#[tokio::main(flavor = "multi_thread", worker_threads = 8)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut addr = "127.0.0.1:3801".to_string();
    let mut api_key = String::new();
    let mut path = "/v1/cascade/decide".to_string();
    let mut out_path: Option<PathBuf> = None;
    let mut mode = "suite".to_string();
    let mut duration_secs: u64 = 5;
    let mut concurrencies = vec![16usize, 64, 128, 256, 384, 512];
    let mut rates = vec![10_000u64, 20_000, 35_000, 50_000];

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--addr" => {
                if let Some(v) = args.next() {
                    addr = v;
                }
            }
            "--api-key" => {
                if let Some(v) = args.next() {
                    api_key = v;
                }
            }
            "--path" => {
                if let Some(v) = args.next() {
                    path = v;
                }
            }
            "--out" => out_path = args.next().map(PathBuf::from),
            "--mode" => {
                if let Some(v) = args.next() {
                    mode = v;
                }
            }
            "--duration" => {
                if let Some(v) = args.next() {
                    duration_secs = v.parse().unwrap_or(5);
                }
            }
            "--concurrencies" => {
                if let Some(v) = args.next() {
                    concurrencies = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                }
            }
            "--rates" => {
                if let Some(v) = args.next() {
                    rates = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
                }
            }
            _ => {}
        }
    }

    let cfg = RunConfig {
        addr,
        path,
        api_key,
        payload: br#"{"text":"reset my card pin immediately please"}"#.to_vec(),
        request_timeout_ms: 4_000,
    };

    let mut results = Vec::new();
    if mode == "suite" || mode == "closed" {
        for &c in &concurrencies {
            results.push(run_closed_loop_level(cfg.clone(), c, duration_secs).await);
        }
    }
    if mode == "suite" || mode == "open" {
        for &r in &rates {
            let workers = (r / 40).clamp(64, 640) as usize;
            results.push(run_open_loop_rate(cfg.clone(), r, duration_secs, workers).await);
        }
    }

    let out = json!({
        "schema": 1,
        "client": "rust_tokio_keepalive_bench",
        "results": results,
    });
    let s = serde_json::to_string_pretty(&out)?;
    if let Some(p) = out_path {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&p, &s)?;
    } else {
        println!("{s}");
    }
    Ok(())
}
